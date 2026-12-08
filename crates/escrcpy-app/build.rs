fn main() {
    println!("cargo:rerun-if-changed=../../resources/windows/app.rc");
    println!("cargo:rerun-if-changed=../../resources/windows/app.manifest");
    println!("cargo:rerun-if-changed=../../resources/icons/app.ico");

    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        embed_resource::compile_for_everything("../../resources/windows/app.rc", embed_resource::NONE)
            .manifest_required()
            .expect("Failed to embed Windows resources (app.rc / app.manifest / app.ico)");
    }
}
