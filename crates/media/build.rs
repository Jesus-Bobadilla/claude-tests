//! Tells the code which FFmpeg it is being compiled against.
fn main() {
    println!("cargo::rustc-check-cfg=cfg(ffmpeg_6_1)");
    if std::env::var_os("DEP_FFMPEG_FFMPEG_6_1").is_some() {
        println!("cargo::rustc-cfg=ffmpeg_6_1");
    }
    println!("cargo::rerun-if-changed=build.rs");
}
