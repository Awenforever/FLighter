//! DXGI Desktop Duplication capture with GPU zone sampling.
//!
//! The duplication texture never leaves the GPU as a full frame. A compute
//! shader averages 8x8 samples inside each LED zone in linear light and writes
//! only one RGBA32F pixel per LED; the CPU maps a tiny staging texture of
//! LED_count x 1 pixels. This keeps screen-sync CPU/memory traffic independent
//! of display resolution.
//!
//! The initial implementation uses the SDR duplication path. HDR format and
//! tone-mapping support are layered on top of the same sampler resources in a
//! follow-up once validated on the reference display.

use std::ffi::c_void;
use std::mem::size_of;
use std::ptr;
use std::slice;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use flighter_core::color::{LinearRgb, MAX_LEDS, Rgb, srgb_to_linear};
use flighter_core::ipc::DisplayOption;
use flighter_core::layout::LedZone;

use windows::Win32::Foundation::{HMODULE, RECT};
use windows::Win32::Graphics::Direct3D::Fxc::D3DCompile;
use windows::Win32::Graphics::Direct3D::{D3D_DRIVER_TYPE_UNKNOWN, D3D_FEATURE_LEVEL_11_0};
use windows::Win32::Graphics::Direct3D11::{
    D3D11_BIND_CONSTANT_BUFFER, D3D11_BIND_UNORDERED_ACCESS, D3D11_BUFFER_DESC,
    D3D11_CPU_ACCESS_READ, D3D11_CREATE_DEVICE_BGRA_SUPPORT, D3D11_MAP_READ,
    D3D11_MAPPED_SUBRESOURCE, D3D11_SDK_VERSION, D3D11_SUBRESOURCE_DATA, D3D11_TEXTURE2D_DESC,
    D3D11_USAGE_DEFAULT, D3D11_USAGE_IMMUTABLE, D3D11_USAGE_STAGING, D3D11CreateDevice,
    ID3D11Buffer, ID3D11ComputeShader, ID3D11Device, ID3D11DeviceContext, ID3D11Resource,
    ID3D11ShaderResourceView, ID3D11Texture2D, ID3D11UnorderedAccessView,
};
use windows::Win32::Graphics::Dxgi::Common::{
    DXGI_FORMAT, DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_FORMAT_R8G8B8A8_UNORM,
    DXGI_FORMAT_R10G10B10A2_UNORM, DXGI_FORMAT_R16G16B16A16_FLOAT, DXGI_FORMAT_R16G16B16A16_UNORM,
    DXGI_FORMAT_R32G32B32A32_FLOAT, DXGI_MODE_ROTATION_IDENTITY, DXGI_MODE_ROTATION_UNSPECIFIED,
    DXGI_SAMPLE_DESC,
};
use windows::Win32::Graphics::Dxgi::{
    CreateDXGIFactory1, DXGI_ERROR_ACCESS_LOST, DXGI_ERROR_DEVICE_REMOVED, DXGI_ERROR_WAIT_TIMEOUT,
    DXGI_OUTDUPL_FRAME_INFO, DXGI_OUTPUT_DESC, IDXGIAdapter, IDXGIAdapter1, IDXGIFactory1,
    IDXGIOutput, IDXGIOutput1, IDXGIOutputDuplication, IDXGIResource,
};
use windows::Win32::Graphics::Gdi::{
    BI_RGB, BITMAPINFO, BITMAPINFOHEADER, COLORONCOLOR, CreateCompatibleDC, CreateDIBSection,
    DIB_RGB_COLORS, DeleteDC, DeleteObject, GetDC, GetMonitorInfoW, HBITMAP, HDC, HGDIOBJ,
    MONITORINFO, MONITORINFOEXW, ReleaseDC, SRCCOPY, SelectObject, SetStretchBltMode, StretchBlt,
};
use windows::Win32::UI::WindowsAndMessaging::MONITORINFOF_PRIMARY;
use windows::core::{Interface, PCSTR};

const SHADER_SOURCE: &[u8] = br#"
cbuffer Zones : register(b0) { float4 Zone[128]; };
cbuffer Params : register(b1) { uint LedCount; uint3 Pad; };
Texture2D<float4> Src : register(t0);
RWTexture2D<float4> Dst : register(u0);

float3 srgb_to_linear(float3 c) {
    float3 lo = c / 12.92;
    float3 hi = pow((c + 0.055) / 1.055, 2.4);
    float3 high = step(0.04045, c);
    return lerp(lo, hi, high);
}

[numthreads(64, 1, 1)]
void main(uint3 tid : SV_DispatchThreadID) {
    uint i = tid.x;
    if (i >= LedCount) return;
    float4 zone = Zone[i];
    uint w, h;
    Src.GetDimensions(w, h);
    int x0 = clamp((int)floor(zone.x * w), 0, (int)w - 1);
    int y0 = clamp((int)floor(zone.y * h), 0, (int)h - 1);
    int x1 = clamp((int)ceil((zone.x + zone.z) * w), x0 + 1, (int)w);
    int y1 = clamp((int)ceil((zone.y + zone.w) * h), y0 + 1, (int)h);
    const int S = 8;
    float3 sum = 0;
    for (int sy = 0; sy < S; ++sy) {
        int py = clamp(y0 + (int)(((sy + 0.5) / S) * (y1 - y0)), y0, y1 - 1);
        for (int sx = 0; sx < S; ++sx) {
            int px = clamp(x0 + (int)(((sx + 0.5) / S) * (x1 - x0)), x0, x1 - 1);
            float3 c = Src.Load(int3(px, py, 0)).rgb;
            sum += srgb_to_linear(saturate(c));
        }
    }
    Dst[uint2(i, 0)] = float4(sum / (S * S), 1.0);
}
"#;

/// One LED sample frame produced by the capture worker.
#[derive(Debug, Clone, Copy)]
pub struct CaptureFrame {
    pub samples: [LinearRgb; MAX_LEDS],
    pub len: usize,
}

impl CaptureFrame {
    fn new(samples: [LinearRgb; MAX_LEDS], len: usize) -> Self {
        Self { samples, len }
    }

    #[must_use]
    pub fn as_slice(&self) -> &[LinearRgb] {
        &self.samples[..self.len.min(MAX_LEDS)]
    }
}

/// Event sent from the capture worker to the engine.
/// The frame variant is large but short-lived and never queues deeply.
#[allow(clippy::large_enum_variant)]
#[derive(Debug, Clone)]
pub enum CaptureEvent {
    Ready {
        display: DisplayOption,
        backend: String,
    },
    /// True when the worker entered the adaptive GDI polling fallback because
    /// Desktop Duplication produced no frame; false when DXGI frames resumed.
    Fallback {
        active: bool,
    },
    Frame(CaptureFrame),
    Error(String),
}

pub const DXGI_BACKEND: &str = "DXGI Desktop Duplication (SDR, GPU zone sampler)";
pub const GDI_FALLBACK_BACKEND: &str = "DXGI Desktop Duplication + GDI 自适应轮询回退";

/// Compare two zone frames in 8-bit sRGB with a small tolerance so that
/// deterministic rounding noise from repeated GDI thumbnail reads does not
/// count as a desktop change.
fn frame_changed(previous: &CaptureFrame, current: &CaptureFrame) -> bool {
    if previous.len != current.len {
        return true;
    }
    previous
        .as_slice()
        .iter()
        .zip(current.as_slice())
        .any(|(left, right)| {
            let a = Rgb::from_linear(*left);
            let b = Rgb::from_linear(*right);
            i16::from(a.r).abs_diff(i16::from(b.r)) >= 3
                || i16::from(a.g).abs_diff(i16::from(b.g)) >= 3
                || i16::from(a.b).abs_diff(i16::from(b.b)) >= 3
        })
}

fn wide_string(bytes: &[u16]) -> String {
    let len = bytes
        .iter()
        .position(|unit| *unit == 0)
        .unwrap_or(bytes.len());
    String::from_utf16_lossy(&bytes[..len])
}

fn display_name(device_name: &str) -> String {
    device_name
        .strip_prefix("\\\\.\\")
        .unwrap_or(device_name)
        .to_string()
}

fn describe_output(output: &IDXGIOutput) -> Result<(DisplayOption, DXGI_OUTPUT_DESC), String> {
    let desc =
        unsafe { output.GetDesc() }.map_err(|error| format!("get display description: {error}"))?;
    let device_name = wide_string(&desc.DeviceName);
    let (width, height) = output_size(&desc);
    let mut info = MONITORINFOEXW::default();
    info.monitorInfo.cbSize = size_of::<MONITORINFOEXW>() as u32;
    let ok = unsafe {
        GetMonitorInfoW(
            desc.Monitor,
            (&mut info as *mut MONITORINFOEXW).cast::<MONITORINFO>(),
        )
    };
    let primary = ok.as_bool() && (info.monitorInfo.dwFlags & MONITORINFOF_PRIMARY) != 0;
    let id = device_name.clone();
    let friendly = format!("{} · {}×{}", display_name(&device_name), width, height);
    Ok((
        DisplayOption {
            id,
            name: friendly,
            width,
            height,
            primary,
        },
        desc,
    ))
}

fn output_size(desc: &DXGI_OUTPUT_DESC) -> (u32, u32) {
    let rect: RECT = desc.DesktopCoordinates;
    let width = (rect.right - rect.left).max(0) as u32;
    let height = (rect.bottom - rect.top).max(0) as u32;
    (width, height)
}

/// List attached DXGI outputs with stable device-name identifiers.
pub fn list_displays() -> Result<Vec<DisplayOption>, String> {
    let factory: IDXGIFactory1 =
        unsafe { CreateDXGIFactory1() }.map_err(|error| format!("create DXGI factory: {error}"))?;
    let mut displays = Vec::new();
    for adapter_index in 0.. {
        let adapter: IDXGIAdapter1 = match unsafe { factory.EnumAdapters1(adapter_index) } {
            Ok(adapter) => adapter,
            Err(_) => break,
        };
        for output_index in 0.. {
            let output: IDXGIOutput = match unsafe { adapter.EnumOutputs(output_index) } {
                Ok(output) => output,
                Err(_) => break,
            };
            let (option, desc) = describe_output(&output)?;
            if desc.AttachedToDesktop.as_bool() {
                displays.push(option);
            }
        }
    }
    if displays.is_empty() {
        return Err("no attached desktop outputs found".into());
    }
    Ok(displays)
}

struct SelectedOutput {
    adapter: IDXGIAdapter,
    output: IDXGIOutput,
    display: DisplayOption,
    desc: DXGI_OUTPUT_DESC,
}

fn select_output(requested: Option<&str>) -> Result<SelectedOutput, String> {
    let factory: IDXGIFactory1 =
        unsafe { CreateDXGIFactory1() }.map_err(|error| format!("create DXGI factory: {error}"))?;
    let mut candidates = Vec::new();
    for adapter_index in 0.. {
        let adapter1: IDXGIAdapter1 = match unsafe { factory.EnumAdapters1(adapter_index) } {
            Ok(adapter) => adapter,
            Err(_) => break,
        };
        let Ok(adapter) = adapter1.cast::<IDXGIAdapter>() else {
            continue;
        };
        for output_index in 0.. {
            let output: IDXGIOutput = match unsafe { adapter.EnumOutputs(output_index) } {
                Ok(output) => output,
                Err(_) => break,
            };
            let (display, desc) = describe_output(&output)?;
            if desc.AttachedToDesktop.as_bool() {
                candidates.push((adapter.clone(), output, display, desc));
            }
        }
    }
    if candidates.is_empty() {
        return Err("no attached desktop outputs found".into());
    }
    if std::env::var_os("FLIGHTER_DEBUG_DXGI").is_some() {
        for (adapter, _, display, desc) in &candidates {
            let adapter_name = unsafe { adapter.GetDesc() }
                .map(|details| {
                    let end = details
                        .Description
                        .iter()
                        .position(|unit| *unit == 0)
                        .unwrap_or(details.Description.len());
                    String::from_utf16_lossy(&details.Description[..end])
                })
                .unwrap_or_else(|_| "unknown adapter".into());
            eprintln!(
                "dxgi candidate: display={} name={} attached={} primary={} adapter={}",
                display.id,
                display.name,
                desc.AttachedToDesktop.as_bool(),
                display.primary,
                adapter_name
            );
        }
    }
    let chosen = requested
        .and_then(|wanted| {
            candidates
                .iter()
                .position(|candidate| candidate.2.id == wanted)
        })
        .or_else(|| candidates.iter().position(|candidate| candidate.2.primary))
        .unwrap_or(0);
    let (adapter, output, display, desc) = candidates.swap_remove(chosen);
    Ok(SelectedOutput {
        adapter,
        output,
        display,
        desc,
    })
}

struct DxgiSampler {
    device: ID3D11Device,
    context: ID3D11DeviceContext,
    duplication: IDXGIOutputDuplication,
    shader: ID3D11ComputeShader,
    zones_buffer: ID3D11Buffer,
    params_buffer: ID3D11Buffer,
    output_resource: ID3D11Resource,
    uav: ID3D11UnorderedAccessView,
    staging_resource: ID3D11Resource,
    display: DisplayOption,
    source_rect: RECT,
    zones: Vec<LedZone>,
    led_count: u32,
}

/// Only 8-bit SDR desktop formats are sampled by the current sRGB shader.
/// HDR desktops (scRGB FP16 / 10-bit) must get an explicit, actionable error
/// instead of silently treating linear scRGB values as sRGB.
fn check_desktop_format(format: DXGI_FORMAT) -> Result<(), String> {
    match format {
        DXGI_FORMAT_B8G8R8A8_UNORM | DXGI_FORMAT_R8G8B8A8_UNORM => Ok(()),
        DXGI_FORMAT_R16G16B16A16_FLOAT
        | DXGI_FORMAT_R10G10B10A2_UNORM
        | DXGI_FORMAT_R16G16B16A16_UNORM => Err(format!(
            "当前显示器处于 HDR/高位深桌面模式（{format:?}）；FLighter 暂不支持 HDR 色调映射，请在 Windows 显示设置切回 SDR 后重试"
        )),
        other => Err(format!(
            "不支持的桌面采集格式 {other:?}；FLighter 目前仅支持 8 位 SDR 桌面"
        )),
    }
}

fn compile_shader() -> Result<Vec<u8>, String> {
    let mut blob: Option<windows::Win32::Graphics::Direct3D::ID3DBlob> = None;
    let mut errors: Option<windows::Win32::Graphics::Direct3D::ID3DBlob> = None;
    let result = unsafe {
        D3DCompile(
            SHADER_SOURCE.as_ptr().cast::<c_void>(),
            SHADER_SOURCE.len(),
            PCSTR::from_raw(c"flighter_zone_sampler.hlsl".as_ptr().cast::<u8>()),
            None,
            None::<&windows::Win32::Graphics::Direct3D::ID3DInclude>,
            PCSTR::from_raw(c"main".as_ptr().cast::<u8>()),
            PCSTR::from_raw(c"cs_5_0".as_ptr().cast::<u8>()),
            0,
            0,
            &mut blob,
            Some(&mut errors),
        )
    };
    if let Err(error) = result {
        let detail = errors
            .as_ref()
            .map(|blob| unsafe {
                let pointer = blob.GetBufferPointer().cast::<u8>();
                let length = blob.GetBufferSize();
                String::from_utf8_lossy(slice::from_raw_parts(pointer, length)).to_string()
            })
            .unwrap_or_default();
        return Err(format!("compile zone shader: {error}: {detail}"));
    }
    let blob = blob.ok_or_else(|| "shader compiler returned no bytecode".to_string())?;
    let bytes = unsafe {
        let pointer = blob.GetBufferPointer().cast::<u8>();
        let length = blob.GetBufferSize();
        slice::from_raw_parts(pointer, length).to_vec()
    };
    Ok(bytes)
}

fn create_immutable_buffer<T: Copy>(
    device: &ID3D11Device,
    data: &[T],
    bind_flags: u32,
    byte_width: u32,
) -> Result<ID3D11Buffer, String> {
    let desc = D3D11_BUFFER_DESC {
        ByteWidth: byte_width,
        Usage: D3D11_USAGE_IMMUTABLE,
        BindFlags: bind_flags,
        CPUAccessFlags: 0,
        MiscFlags: 0,
        StructureByteStride: 0,
    };
    let initial = D3D11_SUBRESOURCE_DATA {
        pSysMem: data.as_ptr().cast::<c_void>(),
        SysMemPitch: 0,
        SysMemSlicePitch: 0,
    };
    let mut buffer: Option<ID3D11Buffer> = None;
    unsafe { device.CreateBuffer(&desc, Some(&initial), Some(&mut buffer)) }
        .map_err(|error| format!("create shader constant buffer: {error}"))?;
    buffer.ok_or_else(|| "device returned no constant buffer".to_string())
}

impl DxgiSampler {
    fn new(requested: Option<&str>, zones: &[LedZone]) -> Result<Self, String> {
        if zones.is_empty() || zones.len() > MAX_LEDS {
            return Err(format!("invalid LED zone count: {}", zones.len()));
        }
        let selected = select_output(requested)?;
        if selected.desc.Rotation != DXGI_MODE_ROTATION_IDENTITY
            && selected.desc.Rotation != DXGI_MODE_ROTATION_UNSPECIFIED
        {
            return Err("rotated displays are not supported by this capture path yet".into());
        }
        let flags = D3D11_CREATE_DEVICE_BGRA_SUPPORT;
        let mut device: Option<ID3D11Device> = None;
        let mut context: Option<ID3D11DeviceContext> = None;
        unsafe {
            D3D11CreateDevice(
                &selected.adapter,
                D3D_DRIVER_TYPE_UNKNOWN,
                HMODULE::default(),
                flags,
                Some(&[D3D_FEATURE_LEVEL_11_0]),
                D3D11_SDK_VERSION,
                Some(&mut device),
                None,
                Some(&mut context),
            )
        }
        .map_err(|error| format!("create D3D11 device: {error}"))?;
        let device =
            device.ok_or_else(|| "D3D11 device creation returned no device".to_string())?;
        let context =
            context.ok_or_else(|| "D3D11 device creation returned no context".to_string())?;
        let output1: IDXGIOutput1 = selected
            .output
            .cast()
            .map_err(|error| format!("cast DXGI output: {error}"))?;
        let duplication = unsafe { output1.DuplicateOutput(&device) }
            .map_err(|error| format!("start desktop duplication: {error}"))?;

        let shader_bytes = compile_shader()?;
        let mut shader: Option<ID3D11ComputeShader> = None;
        unsafe {
            device.CreateComputeShader(
                &shader_bytes,
                None::<&windows::Win32::Graphics::Direct3D11::ID3D11ClassLinkage>,
                Some(&mut shader),
            )
        }
        .map_err(|error| format!("create compute shader: {error}"))?;
        let shader = shader.ok_or_else(|| "device returned no compute shader".to_string())?;

        let mut zone_data = [[0.0_f32; 4]; MAX_LEDS];
        for (slot, zone) in zone_data.iter_mut().zip(zones) {
            *slot = [zone.x, zone.y, zone.w, zone.h];
        }
        let zones_buffer = create_immutable_buffer(
            &device,
            &zone_data,
            D3D11_BIND_CONSTANT_BUFFER.0 as u32,
            (MAX_LEDS * size_of::<[f32; 4]>()) as u32,
        )?;
        let params = [zones.len() as u32, 0, 0, 0];
        let params_buffer = create_immutable_buffer(
            &device,
            &params,
            D3D11_BIND_CONSTANT_BUFFER.0 as u32,
            size_of::<[u32; 4]>() as u32,
        )?;

        let texture_desc = D3D11_TEXTURE2D_DESC {
            Width: zones.len() as u32,
            Height: 1,
            MipLevels: 1,
            ArraySize: 1,
            Format: DXGI_FORMAT_R32G32B32A32_FLOAT,
            SampleDesc: DXGI_SAMPLE_DESC {
                Count: 1,
                Quality: 0,
            },
            Usage: D3D11_USAGE_DEFAULT,
            BindFlags: D3D11_BIND_UNORDERED_ACCESS.0 as u32,
            CPUAccessFlags: 0,
            MiscFlags: 0,
        };
        let mut output_texture: Option<ID3D11Texture2D> = None;
        unsafe { device.CreateTexture2D(&texture_desc, None, Some(&mut output_texture)) }
            .map_err(|error| format!("create LED sample texture: {error}"))?;
        let output_texture =
            output_texture.ok_or_else(|| "device returned no sample texture".to_string())?;
        let output_resource: ID3D11Resource = output_texture
            .cast()
            .map_err(|error| format!("cast sample texture: {error}"))?;

        let mut uav: Option<ID3D11UnorderedAccessView> = None;
        unsafe { device.CreateUnorderedAccessView(&output_resource, None, Some(&mut uav)) }
            .map_err(|error| format!("create sample UAV: {error}"))?;
        let uav = uav.ok_or_else(|| "device returned no sample UAV".to_string())?;

        let staging_desc = D3D11_TEXTURE2D_DESC {
            Usage: D3D11_USAGE_STAGING,
            BindFlags: 0,
            CPUAccessFlags: D3D11_CPU_ACCESS_READ.0 as u32,
            ..texture_desc
        };
        let mut staging: Option<ID3D11Texture2D> = None;
        unsafe { device.CreateTexture2D(&staging_desc, None, Some(&mut staging)) }
            .map_err(|error| format!("create sample staging texture: {error}"))?;
        let staging = staging.ok_or_else(|| "device returned no staging texture".to_string())?;
        let staging_resource: ID3D11Resource = staging
            .cast()
            .map_err(|error| format!("cast staging texture: {error}"))?;

        let duplication_desc = unsafe { duplication.GetDesc() };
        let width = duplication_desc.ModeDesc.Width.max(selected.display.width);
        let height = duplication_desc
            .ModeDesc
            .Height
            .max(selected.display.height);
        let mut display = selected.display;
        display.width = width;
        display.height = height;
        display.name = format!("{} · {}×{}", display_name(&display.id), width, height);

        Ok(Self {
            device,
            context,
            duplication,
            shader,
            zones_buffer,
            params_buffer,
            output_resource,
            uav,
            staging_resource,
            display,
            source_rect: selected.desc.DesktopCoordinates,
            zones: zones.to_vec(),
            led_count: zones.len() as u32,
        })
    }

    fn acquire(&self, timeout_ms: u32) -> Result<Option<CaptureFrame>, String> {
        let mut info = DXGI_OUTDUPL_FRAME_INFO::default();
        let mut resource: Option<IDXGIResource> = None;
        let acquired = unsafe {
            self.duplication
                .AcquireNextFrame(timeout_ms, &mut info, &mut resource)
        };
        match acquired {
            Ok(()) => {}
            Err(error) => {
                let code = error.code();
                if code == DXGI_ERROR_WAIT_TIMEOUT {
                    return Ok(None);
                }
                if code == DXGI_ERROR_ACCESS_LOST || code == DXGI_ERROR_DEVICE_REMOVED {
                    return Err(format!("desktop duplication lost: {error}"));
                }
                return Err(format!("acquire desktop frame: {error}"));
            }
        }
        let resource = match resource {
            Some(resource) => resource,
            None => {
                let _ = unsafe { self.duplication.ReleaseFrame() };
                return Err("desktop duplication returned no resource".into());
            }
        };
        let sampled = self.sample_resource(&resource);
        let released = unsafe { self.duplication.ReleaseFrame() };
        let frame = sampled?;
        if let Err(error) = released {
            return Err(format!("release desktop frame: {error}"));
        }
        Ok(Some(frame))
    }

    fn sample_resource(&self, resource: &IDXGIResource) -> Result<CaptureFrame, String> {
        let texture: ID3D11Texture2D = resource
            .cast()
            .map_err(|error| format!("cast desktop texture: {error}"))?;
        let mut desktop_desc = D3D11_TEXTURE2D_DESC::default();
        unsafe { texture.GetDesc(&mut desktop_desc) };
        check_desktop_format(desktop_desc.Format)?;
        let source: ID3D11Resource = texture
            .cast()
            .map_err(|error| format!("cast desktop resource: {error}"))?;
        let mut srv: Option<ID3D11ShaderResourceView> = None;
        unsafe {
            self.device
                .CreateShaderResourceView(&source, None, Some(&mut srv))
        }
        .map_err(|error| format!("create desktop SRV: {error}"))?;
        let srv = srv.ok_or_else(|| "device returned no desktop SRV".to_string())?;

        let srv_list = [Some(srv)];
        let buffers = [
            Some(self.zones_buffer.clone()),
            Some(self.params_buffer.clone()),
        ];
        let uav_list = [Some(self.uav.clone())];
        unsafe {
            self.context.CSSetShader(&self.shader, None);
            self.context.CSSetConstantBuffers(0, Some(&buffers));
            self.context.CSSetShaderResources(0, Some(&srv_list));
            self.context
                .CSSetUnorderedAccessViews(0, 1, Some(uav_list.as_ptr()), None);
            self.context.Dispatch(self.led_count.div_ceil(64), 1, 1);
        }
        let empty_srv = [None];
        let empty_uav = [None];
        unsafe {
            self.context.CSSetShaderResources(0, Some(&empty_srv));
            self.context
                .CSSetUnorderedAccessViews(0, 1, Some(empty_uav.as_ptr()), None);
            self.context
                .CopyResource(&self.staging_resource, &self.output_resource);
        }
        let mut mapped = D3D11_MAPPED_SUBRESOURCE::default();
        unsafe {
            self.context.Map(
                &self.staging_resource,
                0,
                D3D11_MAP_READ,
                0,
                Some(&mut mapped),
            )
        }
        .map_err(|error| format!("map LED sample staging texture: {error}"))?;
        let mut samples = [LinearRgb::BLACK; MAX_LEDS];
        let count = self.led_count as usize;
        unsafe {
            let pointer = mapped.pData.cast::<[f32; 4]>();
            for (index, sample) in samples.iter_mut().take(count).enumerate() {
                let pixel = *pointer.add(index);
                *sample = LinearRgb::new(
                    pixel[0].clamp(0.0, 1.0),
                    pixel[1].clamp(0.0, 1.0),
                    pixel[2].clamp(0.0, 1.0),
                );
            }
            self.context.Unmap(&self.staging_resource, 0);
        }
        Ok(CaptureFrame::new(samples, count))
    }

    fn display(&self) -> DisplayOption {
        self.display.clone()
    }

    fn gdi_seed(&self) -> Result<CaptureFrame, String> {
        GdiSampler::new(self.source_rect, &self.zones)?.sample()
    }
}

/// Small desktop thumbnail reused for the initial seed and adaptive fallback.
const GDI_THUMB_W: i32 = 128;
const GDI_THUMB_H: i32 = 72;

/// Sample LED zones from a BGRA8 thumbnail (top-down rows).
fn samples_from_thumbnail(pixels: &[u8], zones: &[LedZone]) -> CaptureFrame {
    let mut samples = [LinearRgb::BLACK; MAX_LEDS];
    let width = GDI_THUMB_W;
    let height = GDI_THUMB_H;
    let count = zones.len().min(MAX_LEDS);
    for (index, zone) in zones.iter().take(MAX_LEDS).enumerate() {
        let x0 = ((zone.x * width as f32).floor() as i32).clamp(0, width - 1);
        let y0 = ((zone.y * height as f32).floor() as i32).clamp(0, height - 1);
        let x1 = (((zone.x + zone.w) * width as f32).ceil() as i32).clamp(x0 + 1, width);
        let y1 = (((zone.y + zone.h) * height as f32).ceil() as i32).clamp(y0 + 1, height);
        let mut sum = LinearRgb::BLACK;
        let mut sampled = 0_u32;
        for py in y0..y1 {
            for px in x0..x1 {
                let offset = ((py * width + px) * 4) as usize;
                if offset + 3 >= pixels.len() {
                    continue;
                }
                let b = f32::from(pixels[offset]) / 255.0;
                let g = f32::from(pixels[offset + 1]) / 255.0;
                let r = f32::from(pixels[offset + 2]) / 255.0;
                sum.r += srgb_to_linear(r);
                sum.g += srgb_to_linear(g);
                sum.b += srgb_to_linear(b);
                sampled += 1;
            }
        }
        if sampled > 0 {
            let divisor = sampled as f32;
            samples[index] = LinearRgb::new(sum.r / divisor, sum.g / divisor, sum.b / divisor);
        }
    }
    CaptureFrame::new(samples, count)
}

/// Persistent GDI memory DC + small DIB reused for the initial seed and the
/// adaptive fallback polling so each poll does not churn GDI objects.
struct GdiSampler {
    screen_dc: HDC,
    memory_dc: HDC,
    bitmap: HBITMAP,
    old_object: HGDIOBJ,
    bits: *mut u8,
    source_rect: RECT,
    zones: Vec<LedZone>,
}

// SAFETY: the GDI objects are owned by the sampler and used only from the
// single capture worker thread that created it.
unsafe impl Send for GdiSampler {}

impl GdiSampler {
    fn new(source_rect: RECT, zones: &[LedZone]) -> Result<Self, String> {
        let width = source_rect.right - source_rect.left;
        let height = source_rect.bottom - source_rect.top;
        if width <= 0 || height <= 0 {
            return Err("display has an empty desktop rectangle".into());
        }
        let screen_dc = unsafe { GetDC(None) };
        if screen_dc.0.is_null() {
            return Err("GetDC for the desktop returned null".into());
        }
        let memory_dc = unsafe { CreateCompatibleDC(Some(screen_dc)) };
        if memory_dc.0.is_null() {
            unsafe {
                ReleaseDC(None, screen_dc);
            }
            return Err("CreateCompatibleDC failed".into());
        }
        let header = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: GDI_THUMB_W,
                biHeight: -GDI_THUMB_H,
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..BITMAPINFOHEADER::default()
            },
            ..BITMAPINFO::default()
        };
        let mut bits: *mut c_void = ptr::null_mut();
        let bitmap = match unsafe {
            CreateDIBSection(Some(memory_dc), &header, DIB_RGB_COLORS, &mut bits, None, 0)
        } {
            Ok(bitmap) if !bits.is_null() => bitmap,
            Ok(_) => {
                unsafe {
                    let _ = DeleteDC(memory_dc);
                    ReleaseDC(None, screen_dc);
                }
                return Err("CreateDIBSection returned no pixel memory".into());
            }
            Err(error) => {
                unsafe {
                    let _ = DeleteDC(memory_dc);
                    ReleaseDC(None, screen_dc);
                }
                return Err(format!("CreateDIBSection failed: {error}"));
            }
        };
        let old_object = unsafe { SelectObject(memory_dc, HGDIOBJ(bitmap.0)) };
        unsafe {
            // COLORONCOLOR (fast nearest-neighbor) is sufficient because every
            // LED zone averages dozens of thumbnail pixels in linear light.
            SetStretchBltMode(memory_dc, COLORONCOLOR);
        }
        Ok(Self {
            screen_dc,
            memory_dc,
            bitmap,
            old_object,
            bits: bits.cast::<u8>(),
            source_rect,
            zones: zones.to_vec(),
        })
    }

    fn sample(&self) -> Result<CaptureFrame, String> {
        let width = self.source_rect.right - self.source_rect.left;
        let height = self.source_rect.bottom - self.source_rect.top;
        if width <= 0 || height <= 0 {
            return Err("display has an empty desktop rectangle".into());
        }
        let stretched = unsafe {
            StretchBlt(
                self.memory_dc,
                0,
                0,
                GDI_THUMB_W,
                GDI_THUMB_H,
                Some(self.screen_dc),
                self.source_rect.left,
                self.source_rect.top,
                width,
                height,
                SRCCOPY,
            )
        };
        if !stretched.as_bool() {
            return Err("StretchBlt of the desktop thumbnail failed".into());
        }
        // SAFETY: the DIB section owns GDI_THUMB_W * GDI_THUMB_H * 4 bytes for
        // the lifetime of this sampler.
        let pixels =
            unsafe { slice::from_raw_parts(self.bits, (GDI_THUMB_W * GDI_THUMB_H * 4) as usize) };
        Ok(samples_from_thumbnail(pixels, &self.zones))
    }
}

impl Drop for GdiSampler {
    fn drop(&mut self) {
        unsafe {
            SelectObject(self.memory_dc, self.old_object);
            let _ = DeleteObject(HGDIOBJ(self.bitmap.0));
            let _ = DeleteDC(self.memory_dc);
            ReleaseDC(None, self.screen_dc);
        }
    }
}

/// Spawn the desktop capture worker. It recreates the duplication session on
/// display changes or access loss and stops when the flag is set.
pub fn spawn_capture_worker(
    requested_display: Option<String>,
    zones: Vec<LedZone>,
    emit: impl Fn(CaptureEvent) + Send + 'static,
    stop: Arc<AtomicBool>,
) -> JoinHandle<()> {
    thread::Builder::new()
        .name("flighter-capture".into())
        .spawn(move || {
            while !stop.load(Ordering::Relaxed) {
                match DxgiSampler::new(requested_display.as_deref(), &zones) {
                    Ok(sampler) => {
                        emit(CaptureEvent::Ready {
                            display: sampler.display(),
                            backend: DXGI_BACKEND.into(),
                        });
                        // Desktop Duplication does not deliver a frame until the
                        // desktop changes. Seed the initial colour with one cheap
                        // GDI thumbnail so a static desktop still lights correctly
                        // when the user switches into screen-sync mode.
                        let gdi_sampler: Option<GdiSampler> =
                            match GdiSampler::new(sampler.source_rect, &zones) {
                                Ok(gdi) => Some(gdi),
                                Err(error) => {
                                    emit(CaptureEvent::Error(error));
                                    None
                                }
                            };
                        let mut last_emitted: Option<CaptureFrame> = None;
                        let seed = match gdi_sampler.as_ref() {
                            Some(gdi) => gdi.sample(),
                            None => sampler.gdi_seed(),
                        };
                        match seed {
                            Ok(frame) => {
                                last_emitted = Some(frame);
                                emit(CaptureEvent::Frame(frame));
                            }
                            Err(error) => emit(CaptureEvent::Error(error)),
                        }
                        // Some virtual/remote display environments accept
                        // DuplicateOutput but never deliver a present event, so
                        // acquire() only times out although the desktop changes
                        // visibly. If DXGI has not produced a single frame after
                        // a short grace period, fall back to adaptive GDI
                        // thumbnail polling (fast while changing, slow when idle)
                        // and return to pure DXGI as soon as a DXGI frame arrives.
                        let mut saw_dxgi_frame = false;
                        let mut last_dxgi_wait = Instant::now();
                        let mut fallback_active = false;
                        let mut last_gdi_poll = Instant::now() - Duration::from_secs(5);
                        let mut last_change = Instant::now() - Duration::from_secs(5);
                        while !stop.load(Ordering::Relaxed) {
                            // While in fallback, wait only as long as the time
                            // left until the next GDI poll (capped at 50 ms) so
                            // the worker does not busy-spin between polls, yet
                            // a real DXGI frame still takes over immediately.
                            let interval = if last_change.elapsed() < Duration::from_millis(1500) {
                                Duration::from_millis(50)
                            } else {
                                Duration::from_millis(500)
                            };
                            let acquire_timeout = if fallback_active {
                                let remaining = interval.saturating_sub(last_gdi_poll.elapsed());
                                remaining.as_millis().clamp(4, 50) as u32
                            } else {
                                100
                            };
                            match sampler.acquire(acquire_timeout) {
                                Ok(Some(frame)) => {
                                    if fallback_active {
                                        fallback_active = false;
                                        emit(CaptureEvent::Fallback { active: false });
                                    }
                                    saw_dxgi_frame = true;
                                    last_dxgi_wait = Instant::now();
                                    last_emitted = Some(frame);
                                    emit(CaptureEvent::Frame(frame));
                                }
                                Ok(None) => {
                                    if !saw_dxgi_frame
                                        && last_dxgi_wait.elapsed() >= Duration::from_millis(1200)
                                    {
                                        if !fallback_active {
                                            fallback_active = true;
                                            last_change =
                                                Instant::now() - Duration::from_millis(1600);
                                            emit(CaptureEvent::Fallback { active: true });
                                        }
                                        if last_gdi_poll.elapsed() >= interval
                                            && let Some(gdi) = gdi_sampler.as_ref()
                                        {
                                            last_gdi_poll = Instant::now();
                                            match gdi.sample() {
                                                Ok(frame) => {
                                                    let changed = last_emitted
                                                        .as_ref()
                                                        .map(|previous| {
                                                            frame_changed(previous, &frame)
                                                        })
                                                        .unwrap_or(true);
                                                    if changed {
                                                        last_emitted = Some(frame);
                                                        last_change = Instant::now();
                                                        emit(CaptureEvent::Frame(frame));
                                                    }
                                                }
                                                Err(error) => emit(CaptureEvent::Error(error)),
                                            }
                                        }
                                    }
                                }
                                Err(error) => {
                                    emit(CaptureEvent::Error(error));
                                    break;
                                }
                            }
                        }
                    }
                    Err(error) => emit(CaptureEvent::Error(error)),
                }
                for _ in 0..5 {
                    if stop.load(Ordering::Relaxed) {
                        return;
                    }
                    thread::sleep(Duration::from_millis(100));
                }
            }
        })
        .expect("spawn capture worker")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wide_device_names_strip_to_friendly_form() {
        assert_eq!(display_name("\\\\.\\DISPLAY1"), "DISPLAY1");
        assert_eq!(display_name("DISPLAY2"), "DISPLAY2");
    }

    #[test]
    fn shader_source_has_main_and_zone_buffer() {
        let source = String::from_utf8_lossy(SHADER_SOURCE);
        assert!(source.contains("void main"));
        assert!(source.contains("float4 Zone[128]"));
        assert!(source.contains("srgb_to_linear"));
    }

    #[test]
    fn thumbnail_sampling_uses_bgra_order_and_zone_average() {
        let mut pixels = vec![0_u8; (GDI_THUMB_W * GDI_THUMB_H * 4) as usize];
        for y in 0..GDI_THUMB_H {
            for x in 0..GDI_THUMB_W {
                let offset = ((y * GDI_THUMB_W + x) * 4) as usize;
                if x < GDI_THUMB_W / 2 {
                    pixels[offset] = 255; // blue channel in BGRA order
                } else {
                    pixels[offset + 1] = 255; // green channel
                }
            }
        }
        let zones = vec![
            LedZone::new(0.0, 0.0, 0.5, 1.0),
            LedZone::new(0.5, 0.0, 0.5, 1.0),
        ];
        let frame = samples_from_thumbnail(&pixels, &zones);
        assert_eq!(frame.len, 2);
        let left = Rgb::from_linear(frame.as_slice()[0]);
        assert!(left.b > 240 && left.r < 5 && left.g < 5);
        let right = Rgb::from_linear(frame.as_slice()[1]);
        assert!(right.g > 240 && right.r < 5 && right.b < 5);
        let single = samples_from_thumbnail(&pixels, &[LedZone::new(0.0, 0.0, 1.0, 1.0)]);
        let avg = Rgb::from_linear(single.as_slice()[0]);
        assert!(avg.b > 100 && avg.g > 100 && avg.r < 5);
    }

    #[test]
    fn frame_change_detection_ignores_tiny_rounding_noise() {
        let base = CaptureFrame::new([LinearRgb::new(0.2, 0.3, 0.4); MAX_LEDS], 8);
        let nearly_same = CaptureFrame::new([LinearRgb::new(0.2005, 0.3005, 0.4005); MAX_LEDS], 8);
        assert!(!frame_changed(&base, &nearly_same));
        let mut samples = [LinearRgb::new(0.2, 0.3, 0.4); MAX_LEDS];
        samples[3] = LinearRgb::new(0.9, 0.1, 0.1);
        let changed = CaptureFrame::new(samples, 8);
        assert!(frame_changed(&base, &changed));
        let other_len = CaptureFrame::new([LinearRgb::new(0.2, 0.3, 0.4); MAX_LEDS], 9);
        assert!(frame_changed(&base, &other_len));
    }

    #[test]
    fn only_eight_bit_sdr_desktop_formats_are_sampled() {
        assert!(check_desktop_format(DXGI_FORMAT_B8G8R8A8_UNORM).is_ok());
        assert!(check_desktop_format(DXGI_FORMAT_R8G8B8A8_UNORM).is_ok());
        let hdr_fp16 = check_desktop_format(DXGI_FORMAT_R16G16B16A16_FLOAT).unwrap_err();
        assert!(hdr_fp16.contains("HDR"));
        let hdr_10bit = check_desktop_format(DXGI_FORMAT_R10G10B10A2_UNORM).unwrap_err();
        assert!(hdr_10bit.contains("HDR"));
        let unknown = check_desktop_format(DXGI_FORMAT_R32G32B32A32_FLOAT).unwrap_err();
        assert!(unknown.contains("8 位 SDR"));
    }

    #[test]
    #[ignore = "requires an interactive desktop session"]
    fn live_desktop_sampling_smoke() {
        use std::time::Instant;
        let zones = flighter_core::layout::led_zones(
            flighter_core::layout::EdgeCounts::default_for(63),
            0.12,
            false,
        );
        let sampler = DxgiSampler::new(None, &zones).expect("create DXGI sampler");
        println!("display: {:?}", sampler.display());
        let seed = sampler.gdi_seed().expect("GDI initial seed");
        let seed_colors: Vec<String> = seed
            .as_slice()
            .iter()
            .take(5)
            .map(|c| flighter_core::color::Rgb::from_linear(*c).to_hex())
            .collect();
        println!(
            "gdi seed len={} first={:?}",
            seed.as_slice().len(),
            seed_colors
        );
        assert_eq!(seed.as_slice().len(), 63);
        let start = Instant::now();
        let mut frames = 0_usize;
        while start.elapsed() < Duration::from_secs(2) {
            match sampler.acquire(200) {
                Ok(Some(frame)) => {
                    frames += 1;
                    if frames == 1 {
                        let sample = frame.as_slice();
                        let colors: Vec<String> = sample
                            .iter()
                            .take(5)
                            .map(|c| flighter_core::color::Rgb::from_linear(*c).to_hex())
                            .collect();
                        println!("first frame len={} first={:?}", sample.len(), colors);
                    }
                }
                Ok(None) => {}
                Err(error) => panic!("capture failed: {error}"),
            }
        }
        println!("dxgi frames in 2s: {frames}");
        assert!(frames < 10_000, "unexpectedly high frame count");
    }
}
