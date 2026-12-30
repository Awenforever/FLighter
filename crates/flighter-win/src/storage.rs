//! Persistent configuration storage with last-known-good recovery.
//!
//! Files live under the directory passed to ConfigStore (production uses
//! %LOCALAPPDATA%\FLighter). Writes go to a unique temp file, are flushed, then
//! replace config.json; the previous valid config.json is retained as
//! config.last-good.json. A corrupt or truncated config never erases the last
//! good copy and is preserved as config.corrupt-<timestamp>.json.

use std::fmt;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use flighter_core::config::Config;

pub const CONFIG_FILE: &str = "config.json";
pub const LAST_GOOD_FILE: &str = "config.last-good.json";
pub const LOG_DIR: &str = "logs";

static TEMP_COUNTER: AtomicU64 = AtomicU64::new(0);

#[derive(Debug)]
pub enum StorageError {
    Io(io::Error),
    NoLocalAppData,
}

impl fmt::Display for StorageError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io(error) => write!(f, "storage I/O error: {error}"),
            Self::NoLocalAppData => f.write_str("LOCALAPPDATA is not defined"),
        }
    }
}

impl std::error::Error for StorageError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Io(error) => Some(error),
            Self::NoLocalAppData => None,
        }
    }
}

impl From<io::Error> for StorageError {
    fn from(error: io::Error) -> Self {
        Self::Io(error)
    }
}

/// Result of loading configuration. Notice is a user-facing recovery message.
#[derive(Debug, Clone)]
pub struct LoadResult {
    pub config: Config,
    pub notice: Option<String>,
}

#[derive(Debug, Clone)]
pub struct ConfigStore {
    dir: PathBuf,
}

impl ConfigStore {
    #[must_use]
    pub fn new(dir: impl Into<PathBuf>) -> Self {
        Self { dir: dir.into() }
    }

    /// Default user-scoped location: %LOCALAPPDATA%\FLighter. The
    /// FLIGHTER_DATA_DIR override is used for portable/dev/test runs.
    pub fn default_location() -> Result<Self, StorageError> {
        if let Some(dir) = std::env::var_os("FLIGHTER_DATA_DIR") {
            return Ok(Self::new(PathBuf::from(dir)));
        }
        let local = std::env::var_os("LOCALAPPDATA").ok_or(StorageError::NoLocalAppData)?;
        Ok(Self::new(PathBuf::from(local).join("FLighter")))
    }

    #[must_use]
    pub fn directory(&self) -> &Path {
        &self.dir
    }

    #[must_use]
    pub fn config_path(&self) -> PathBuf {
        self.dir.join(CONFIG_FILE)
    }

    #[must_use]
    pub fn last_good_path(&self) -> PathBuf {
        self.dir.join(LAST_GOOD_FILE)
    }

    #[must_use]
    pub fn logs_dir(&self) -> PathBuf {
        self.dir.join(LOG_DIR)
    }

    /// Ensure the store directory and logs directory exist.
    pub fn ensure_dirs(&self) -> Result<(), StorageError> {
        fs::create_dir_all(self.logs_dir())?;
        Ok(())
    }

    /// Load config.json, recovering from last-good on corruption.
    pub fn load_or_recover(&self) -> LoadResult {
        let config_path = self.config_path();
        match fs::read_to_string(&config_path) {
            Ok(text) => match Config::from_json(&text) {
                Ok(config) => LoadResult {
                    config,
                    notice: None,
                },
                Err(error) => {
                    let preserved = self.preserve_corrupt(&text);
                    let mut result = self.try_last_good();
                    let suffix = preserved
                        .as_ref()
                        .map(|path| format!("，损坏文件已保存为 {}", path.display()))
                        .unwrap_or_default();
                    result.notice = Some(format!(
                        "配置文件无法解析（{error}），{}，已恢复上次正常配置{suffix}",
                        result
                            .notice
                            .clone()
                            .unwrap_or_else(|| "使用默认设置".into())
                    ));
                    result
                }
            },
            Err(error) if error.kind() == io::ErrorKind::NotFound => self.try_last_good(),
            Err(error) => LoadResult {
                config: Config::default(),
                notice: Some(format!("读取配置失败（{error}），本次使用默认设置")),
            },
        }
    }

    fn try_last_good(&self) -> LoadResult {
        match fs::read_to_string(self.last_good_path())
            .ok()
            .and_then(|text| Config::from_json(&text).ok())
        {
            Some(config) => {
                // Repair the primary file so the next launch is clean.
                let _ = self.write_config_atomically(&config);
                LoadResult {
                    config,
                    notice: Some("已从上次正常配置恢复".into()),
                }
            }
            None => LoadResult {
                config: Config::default(),
                notice: None,
            },
        }
    }

    fn preserve_corrupt(&self, text: &str) -> Option<PathBuf> {
        let millis = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|duration| duration.as_millis())
            .unwrap_or(0);
        let path = self.dir.join(format!(
            "config.corrupt-{millis}-{}.json",
            std::process::id()
        ));
        fs::write(&path, text).ok().map(|()| path)
    }

    /// Persist config atomically while preserving the previous valid copy.
    pub fn save(&self, config: &Config) -> Result<(), StorageError> {
        fs::create_dir_all(&self.dir)?;
        let config_path = self.config_path();
        let last_good = self.last_good_path();

        // Only promote an existing, parseable config.json to last-good.
        if let Ok(previous) = fs::read_to_string(&config_path)
            && let Ok(mut parsed) = Config::from_json(&previous)
        {
            parsed.normalize();
            let previous_json = parsed
                .to_json_pretty()
                .map_err(|error| StorageError::Io(io::Error::other(error)))?;
            write_atomic(&last_good, &previous_json)?;
        }

        let json = config
            .to_json_pretty()
            .map_err(|error| StorageError::Io(io::Error::other(error)))?;
        write_atomic(&config_path, &json)
    }

    fn write_config_atomically(&self, config: &Config) -> Result<(), StorageError> {
        fs::create_dir_all(&self.dir)?;
        let json = config
            .to_json_pretty()
            .map_err(|error| StorageError::Io(io::Error::other(error)))?;
        write_atomic(&self.config_path(), &json)
    }
}

fn write_atomic(path: &Path, text: &str) -> Result<(), StorageError> {
    let parent = path.parent().ok_or(StorageError::NoLocalAppData)?;
    let counter = TEMP_COUNTER.fetch_add(1, Ordering::Relaxed);
    let file_name = path
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or("config.json");
    let temp = parent.join(format!(".{file_name}.tmp-{}-{counter}", std::process::id()));
    let result = (|| -> Result<(), StorageError> {
        use std::io::Write;
        let mut file = fs::File::create(&temp)?;
        file.write_all(text.as_bytes())?;
        file.sync_all()?;
        drop(file);
        fs::rename(&temp, path)?;
        Ok(())
    })();
    if result.is_err() {
        let _ = fs::remove_file(&temp);
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    use flighter_core::model::Mode;

    fn temp_store(tag: &str) -> ConfigStore {
        let millis = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_millis();
        let counter = TEMP_COUNTER.fetch_add(1, Ordering::Relaxed);
        let base = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../.scratch/test-temp");
        let dir = base.join(format!(
            "flighter-storage-{tag}-{millis}-{}-{counter}",
            std::process::id()
        ));
        ConfigStore::new(dir)
    }

    #[test]
    fn first_run_returns_defaults_without_notice() {
        let store = temp_store("first-run");
        let loaded = store.load_or_recover();
        assert_eq!(loaded.config, Config::default());
        assert!(loaded.notice.is_none());
    }

    #[test]
    fn save_and_load_roundtrip_and_keep_last_good() {
        let store = temp_store("roundtrip");
        store.ensure_dirs().unwrap();
        let first = Config {
            power: true,
            mode: Mode::Screen,
            brightness: 44,
            ..Config::default()
        };
        store.save(&first).unwrap();
        assert!(!store.last_good_path().exists());

        let mut second = first.clone();
        second.brightness = 77;
        store.save(&second).unwrap();
        assert!(store.last_good_path().exists());
        let loaded = store.load_or_recover();
        assert_eq!(loaded.config, second);
        assert!(loaded.notice.is_none());

        let last_good =
            Config::from_json(&fs::read_to_string(store.last_good_path()).unwrap()).unwrap();
        assert_eq!(last_good, first);
        let _ = fs::remove_dir_all(store.directory());
    }

    #[test]
    fn corrupt_primary_recovers_last_good_and_preserves_corrupt_copy() {
        let store = temp_store("corrupt");
        store.ensure_dirs().unwrap();
        let first = Config {
            brightness: 31,
            ..Config::default()
        };
        store.save(&first).unwrap();
        let mut second = first.clone();
        second.brightness = 88;
        store.save(&second).unwrap();

        fs::write(store.config_path(), b"{ truncated").unwrap();
        let loaded = store.load_or_recover();
        assert_eq!(loaded.config, first);
        let notice = loaded.notice.unwrap();
        assert!(
            notice.contains("损坏文件") || notice.contains("恢复"),
            "{notice}"
        );
        let corrupt_files: Vec<_> = fs::read_dir(store.directory())
            .unwrap()
            .filter_map(Result::ok)
            .filter(|entry| {
                entry
                    .file_name()
                    .to_string_lossy()
                    .starts_with("config.corrupt-")
            })
            .collect();
        assert_eq!(corrupt_files.len(), 1);
        let repaired =
            Config::from_json(&fs::read_to_string(store.config_path()).unwrap()).unwrap();
        assert_eq!(repaired, first);
        let _ = fs::remove_dir_all(store.directory());
    }

    #[test]
    fn corrupt_primary_without_last_good_falls_back_to_defaults() {
        let store = temp_store("no-last-good");
        store.ensure_dirs().unwrap();
        fs::write(store.config_path(), b"not json").unwrap();
        let loaded = store.load_or_recover();
        assert_eq!(loaded.config, Config::default());
        assert!(loaded.notice.is_some());
        assert!(store.config_path().exists());
        let _ = fs::remove_dir_all(store.directory());
    }

    #[test]
    fn writes_are_utf8_without_bom() {
        let store = temp_store("bom");
        store.save(&Config::default()).unwrap();
        let bytes = fs::read(store.config_path()).unwrap();
        assert!(!bytes.starts_with(&[0xEF, 0xBB, 0xBF]));
        assert!(str::from_utf8(&bytes).is_ok());
        let _ = fs::remove_dir_all(store.directory());
    }
}
