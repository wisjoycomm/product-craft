//! Windows only: embed the app icon and version info (VERSIONINFO) into `product-craft.exe`.
//!
//! On every other target this does nothing for Windows resources. On all targets, the build
//! channel comes from `PRODUCT_CRAFT_BUILD_CHANNEL`: `nightly-v1` compiles a Nightly build with
//! its own version identity, `stable`/unset is the stable build, and anything else is refused.

#[path = "src/build_channel.rs"]
mod build_channel;

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=src/build_channel.rs");
    println!("cargo:rerun-if-changed=../../assets/app-icon/product-craft.ico");
    println!("cargo:rerun-if-changed=../../assets/app-icon/product-craft-nightly.ico");
    println!("cargo:rerun-if-env-changed=PRODUCT_CRAFT_REQUIRE_WINRES");
    println!("cargo:rerun-if-env-changed=PRODUCT_CRAFT_BUILD_SHA");
    println!("cargo:rerun-if-env-changed=PRODUCT_CRAFT_BUILD_CHANNEL");
    println!("cargo:rerun-if-env-changed=PRODUCT_CRAFT_VERSION");
    println!("cargo:rustc-check-cfg=cfg(product_craft_nightly_v1)");

    let nightly = match std::env::var("PRODUCT_CRAFT_BUILD_CHANNEL").as_deref() {
        Ok("nightly-v1") => {
            println!("cargo:rustc-cfg=product_craft_nightly_v1");
            true
        }
        Ok("stable" | "") | Err(std::env::VarError::NotPresent) => false,
        _ => {
            eprintln!("unsupported PRODUCT_CRAFT_BUILD_CHANNEL (expected stable or nightly-v1)");
            std::process::exit(1);
        }
    };
    let built_version = if nightly {
        match std::env::var("PRODUCT_CRAFT_VERSION") {
            Ok(version) if build_channel::is_nightly_version(&version) => version,
            _ => {
                eprintln!("nightly-v1 requires an explicit PRODUCT_CRAFT_VERSION feed identity");
                std::process::exit(1);
            }
        }
    } else {
        std::env::var("CARGO_PKG_VERSION").unwrap_or_default()
    };
    println!("cargo:rustc-env=PRODUCT_CRAFT_BUILT_VERSION={built_version}");

    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }
    let mut res = winresource::WindowsResource::new();
    res.set_icon(build_channel::windows_icon_path(nightly))
        .set("ProductName", if nightly { "ProductCraft Nightly" } else { "Product Craft" })
        .set(
            "FileDescription",
            if nightly { "Product Craft Nightly: find out how any software works" } else { "Product Craft: find out how any software works" },
        )
        .set("LegalCopyright", "Copyright (c) the ArtCraft Team and the Product Craft contributors. MIT OR Apache-2.0.")
        .set("OriginalFilename", "product-craft.exe")
        .set("InternalName", "product-craft");
    if nightly {
        // The Launcher verifies the PE ProductVersion against the exact feed identity, not FileVersion.
        res.set("ProductVersion", &built_version);
    }
    if let Err(e) = res.compile() {
        if std::env::var_os("PRODUCT_CRAFT_REQUIRE_WINRES").is_some() {
            println!("cargo::error=embedding Windows resources failed: {e}");
            return;
        }
        println!("cargo:warning=product-craft.exe built without icon/version resources: {e}");
    }
}
