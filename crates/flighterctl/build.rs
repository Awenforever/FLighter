include!(concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../support/embed_icon.rs"
));

fn main() {
    embed_flighter_icon();
}
