use std::env;
use std::path::PathBuf;
use std::process::Command;

fn main() {
    let out = PathBuf::from(env::var("OUT_DIR").expect("OUT_DIR"));
    let obj = out.join("mtk_hal.o");
    let lib = out.join("libmtk_hal.a");

    let gcc = env::var("CC").unwrap_or_else(|_| "gcc".to_string());
    let status = Command::new(&gcc)
        .args([
            "-O2",
            "-std=c11",
            "-D_GNU_SOURCE",
            "-Wall",
            "-Wextra",
            "-Wno-unused-parameter",
            "-c",
            "clib/mtk_hal.c",
            "-o",
        ])
        .arg(&obj)
        .status()
        .unwrap_or_else(|e| panic!("failed to run {gcc}: {e}"));
    assert!(status.success(), "C compilation failed");

    let ar = env::var("AR").unwrap_or_else(|_| "ar".to_string());
    let status = Command::new(&ar)
        .arg("crs")
        .arg(&lib)
        .arg(&obj)
        .status()
        .unwrap_or_else(|e| panic!("failed to run {ar}: {e}"));
    assert!(status.success(), "ar failed");

    println!("cargo:rustc-link-search=native={}", out.display());
    println!("cargo:rustc-link-lib=static=mtk_hal");
    println!("cargo:rerun-if-changed=clib/mtk_hal.c");
    println!("cargo:rerun-if-changed=clib/mtk_hal.h");
}
