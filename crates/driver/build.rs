fn main() {
    for file in [
        "driver.cpp",
        "direct.cpp",
        "direct.h",
        "pixels.cpp",
        "pixels.h",
        "shared.h",
    ] {
        println!("cargo:rerun-if-changed=shim/{file}");
    }
    if std::env::var("CARGO_CFG_WINDOWS").is_err() {
        return;
    }
    cc::Build::new()
        .cpp(true)
        .std("c++17")
        .include("third_party/openvr")
        .define("NOMINMAX", None)
        .define("WIN32_LEAN_AND_MEAN", None)
        .flag_if_supported("/utf-8")
        .file("shim/driver.cpp")
        .file("shim/direct.cpp")
        .file("shim/pixels.cpp")
        .compile("steamvr_test_rig_driver");
    println!("cargo:rustc-link-lib=d3d11");
    println!("cargo:rustc-link-lib=dxgi");
}
