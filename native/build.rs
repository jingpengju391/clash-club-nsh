mod version;

fn main() {
    version::generate();
    #[cfg(windows)]
    {
        println!("cargo:rerun-if-changed=app.rc");
        println!("cargo:rerun-if-changed=../resources/icon.ico");
        embed_resource::compile_for("app.rc", ["clash-party-native"], embed_resource::NONE)
            .manifest_required()
            .expect("failed to embed the Windows application icon");
    }
}
