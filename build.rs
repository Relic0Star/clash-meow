use std::{env, path::PathBuf, process::Command};

fn main() {
    if env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }
    println!("cargo:rerun-if-changed=icon.ico");
    println!("cargo:rerun-if-changed=clash-meow.rc");
    println!("cargo:rerun-if-env-changed=RC");
    println!("cargo:rerun-if-env-changed=WindowsSdkDir");
    let output = PathBuf::from(env::var_os("OUT_DIR").unwrap());
    let mut compiler = env::var_os("RC").map(PathBuf::from);
    let msvc = env::var("CARGO_CFG_TARGET_ENV").as_deref() == Ok("msvc");
    let resource = if msvc {
        // A normal cargo shell does not necessarily have the Windows SDK on PATH.
        if compiler.is_none() {
            let sdk = env::var_os("WindowsSdkDir")
                .map(PathBuf::from)
                .unwrap_or_else(|| {
                    PathBuf::from(env::var_os("ProgramFiles(x86)").unwrap_or_default())
                        .join(r"Windows Kits\10")
                });
            let host = match env::consts::ARCH {
                "aarch64" => "arm64",
                "x86" => "x86",
                _ => "x64",
            };
            compiler = std::fs::read_dir(sdk.join("bin"))
                .into_iter()
                .flatten()
                .flatten()
                .map(|e| e.path().join(host).join("rc.exe"))
                .filter(|p| p.is_file())
                .max();
        }
        let result = output.join("clash-meow.res");
        let status = Command::new(compiler.unwrap_or_else(|| "rc.exe".into()))
            .args(["/nologo", "/fo"])
            .arg(&result)
            .arg("clash-meow.rc")
            .status()
            .expect("Install Windows SDK or set RC to rc.exe");
        assert!(status.success(), "Resource compilation failed");
        result
    } else {
        let result = output.join("clash-meow.o");
        let status = Command::new(compiler.unwrap_or_else(|| "windres".into()))
            .args(["-i", "clash-meow.rc", "-O", "coff", "-o"])
            .arg(&result)
            .status()
            .expect("Install windres or set RC to the resource compiler");
        assert!(status.success(), "Resource compilation failed");
        result
    };
    println!("cargo:rustc-link-arg={}", resource.display());
}
