//! What Task Manager calls the archiver, and that it knows long paths.
fn main() {
    println!("cargo:rerun-if-changed=../shell/res/smooth.manifest");
    println!("cargo:rerun-if-changed=../shell/res/smooth.ico");
    let mut r = winresource::WindowsResource::new();
    r.set_icon("../shell/res/smooth.ico")
        .set_manifest_file("../shell/res/smooth.manifest")
        .set("ProductName", "Smooth RU")
        .set("FileDescription", "Архиватор Smooth RU")
        .set("CompanyName", "Smooth contributors, by-sonic")
        .set("OriginalFilename", "smooth-archiver.exe")
        .set("InternalName", "smooth-archiver")
        .set("LegalCopyright", "Smooth contributors, GPL-3.0");
    if let Err(e) = r.compile() {
        // The program works without it, for those who build without the resource compiler.
        println!("cargo:warning=no icon: {e}");
    }
}
