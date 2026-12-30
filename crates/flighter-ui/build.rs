include!(concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../support/embed_icon.rs"
));

fn main() {
    slint_build::compile("ui/app.slint").expect("compile Slint UI");
    embed_flighter_icon();
}
