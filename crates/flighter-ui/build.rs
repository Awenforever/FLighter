include!(concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../support/embed_icon.rs"
));

fn main() {
    let config = slint_build::CompilerConfiguration::new()
        .with_default_translation_context(slint_build::DefaultTranslationContext::None)
        .with_bundled_translations("translations");
    slint_build::compile_with_config("ui/app.slint", config).expect("compile Slint UI");
    embed_flighter_icon();
}
