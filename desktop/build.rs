use std::{env, fs, path::PathBuf, process::Command};

fn sdk_compiler() -> PathBuf {
    // Regular PowerShell sessions may not inherit the Developer Prompt's PATH.
    let root = env::var_os("ProgramFiles(x86)")
        .map(PathBuf::from)
        .unwrap_or_default()
        .join("Windows Kits/10/bin");
    fs::read_dir(root)
        .into_iter()
        .flatten()
        .flatten()
        .map(|dir| dir.path().join("x64/rc.exe"))
        .filter(|file| file.is_file())
        .max()
        .unwrap_or_else(|| "rc.exe".into())
}

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=../assets/flashtruth.ico");
    println!("cargo:rerun-if-changed=../packaging/windows.rc");
    println!("cargo:rerun-if-env-changed=RC");
    println!("cargo:rerun-if-changed=../packaging/beta-number.txt");
    let beta = include_str!("../packaging/beta-number.txt")
        .trim()
        .parse::<u16>()
        .expect("Invalid beta number");
    let version = env!("CARGO_PKG_VERSION");
    println!("cargo:rustc-env=FLASHTRUTH_VERSION={version}-beta.{beta}");
    if env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }
    let out = PathBuf::from(env::var_os("OUT_DIR").unwrap());
    let rc = include_str!("../packaging/windows.rc")
        .replace("@NUMERIC@", &version.replace('.', ","))
        .replace("@VERSION@", version)
        .replace("@BETA@", &beta.to_string());
    fs::write(out.join("app.rc"), rc).unwrap();
    fs::copy("../assets/flashtruth.ico", out.join("app.ico")).unwrap();
    let msvc = env::var("CARGO_CFG_TARGET_ENV").unwrap() == "msvc";
    let output = if msvc { "app.res" } else { "app.o" };
    let compiler = env::var_os("RC").map(PathBuf::from).unwrap_or_else(|| {
        if msvc {
            sdk_compiler()
        } else if cfg!(windows) {
            "windres".into()
        } else {
            format!(
                "{}-w64-mingw32-windres",
                env::var("CARGO_CFG_TARGET_ARCH").unwrap()
            )
            .into()
        }
    });
    let mut cmd = Command::new(compiler);
    cmd.current_dir(&out);
    if msvc {
        cmd.args(["/nologo", "/fo", output, "app.rc"]);
    } else {
        cmd.args(["-i", "app.rc", "-O", "coff", "-o", output]);
    }
    assert!(
        cmd.status()
            .expect("Windows resource compiler unavailable (set RC)")
            .success(),
        "Windows resource compilation failed"
    );
    println!(
        "cargo:rustc-link-arg-bin=flashtruth={}",
        out.join(output).display()
    );
}
