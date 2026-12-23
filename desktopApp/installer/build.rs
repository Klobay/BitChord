fn main() {
    println!("cargo:rerun-if-changed=setup.rc");
    println!("cargo:rerun-if-changed=setup.manifest");
    // The icon, and a manifest: no administrator, sharp at any scale, long paths.
    embed_resource::compile_for("setup.rc", ["bitchord-setup"], embed_resource::NONE).manifest_required().unwrap();
}
