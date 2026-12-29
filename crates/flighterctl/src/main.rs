fn main() {
    println!(
        "flighterctl {} - diagnostics scaffold (dry-run only)",
        flighter_core::VERSION
    );
    println!("Device access is disabled in this build. Automated tests use the mock transport.");
}
