fn main() {
    println!(
        "flighterctl {} - diagnostics scaffold (dry-run only)",
        flighter_core::VERSION
    );
    println!("No device access is available in this build.");
    let _ = std::mem::size_of::<flighter_device::core::protocol::ProtocolError>();
}
