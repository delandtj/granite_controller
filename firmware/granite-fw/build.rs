use std::path::Path;
use std::process::Command;
use std::time::{SystemTime, UNIX_EPOCH};

fn main() {
    embuild::espidf::sysenv::output();

    // esp-idf-sys turns every sdkconfig symbol into a cfg, but only the
    // ones it knows at build time land in cargo's check-cfg list. This one
    // appears only when the build includes sdkconfig.defaults.signing, so
    // declare it here or `cargo clippy -D warnings` trips on it.
    println!("cargo::rustc-check-cfg=cfg(esp_idf_secure_signed_on_update_no_secure_boot)");

    // The fleet recovery public key may be baked in at build time
    // (ADR 0001 component 13). option_env! alone would not notice a change.
    println!("cargo:rerun-if-env-changed=FLEET_RECOVERY_PUBKEY");

    check_app_version();

    // Every HTTPS handshake goes through `__wrap_esp_tls_server_session_create`
    // in src/http.rs, which gives the idle task a turn first.
    println!("cargo:rustc-link-arg-bins=-Wl,--wrap=esp_tls_server_session_create");

    // Any rerun-if-changed turns off cargo's default (rerun on any change
    // in the package), so name every input the commit and stamp describe:
    // this crate's and its path dependencies' sources, and git's HEAD,
    // branch ref and index, so a commit or checkout also reruns.
    for p in [
        "src",
        "examples",
        "Cargo.toml",
        "Cargo.lock",
        "../granite-core/src",
        "../granite-core/Cargo.toml",
        "../granite-proto/src",
        "../granite-proto/Cargo.toml",
        "../mcp2518fd/src",
        "../mcp2518fd/Cargo.toml",
    ] {
        println!("cargo:rerun-if-changed={p}");
    }
    let commit = git_commit();
    println!("cargo:rustc-env=GRANITE_GIT_COMMIT={commit}");

    // Build timestamp: the clock starts here until SNTP syncs (ADR
    // component 6) and it is the notBefore of the device certificate
    // (component 13). It changes whenever one of the inputs above does.
    let secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    println!("cargo:rustc-env=GRANITE_BUILD_UNIX={secs}");
    println!("cargo:rustc-env=GRANITE_BUILD_X509={}", x509_time(secs));
    println!("cargo:rustc-env=GRANITE_BUILD_ISO={}", iso_time(secs));
}

/// Short commit of the checkout, `+dirty` when tracked files under
/// firmware/ differ from it, `unknown` without git. Also asks cargo to
/// rerun when HEAD moves.
fn git_commit() -> String {
    let git = |args: &[&str]| -> Option<String> {
        let out = Command::new("git").args(args).output().ok()?;
        out.status
            .success()
            .then(|| String::from_utf8_lossy(&out.stdout).trim().to_string())
    };
    let Some(git_dir) = git(&["rev-parse", "--absolute-git-dir"]) else {
        return "unknown".into();
    };
    let git_dir = Path::new(&git_dir);
    println!("cargo:rerun-if-changed={}", git_dir.join("HEAD").display());
    println!("cargo:rerun-if-changed={}", git_dir.join("index").display());
    println!("cargo:rerun-if-changed={}", git_dir.join("packed-refs").display());
    if let Some(branch) = git(&["symbolic-ref", "-q", "HEAD"]) {
        println!("cargo:rerun-if-changed={}", git_dir.join(branch).display());
    }
    let Some(commit) = git(&["rev-parse", "--short=7", "HEAD"]) else {
        return "unknown".into();
    };
    let dirty = git(&["--no-optional-locks", "status", "--porcelain", "--untracked-files=no", "--", ".."])
        .is_some_and(|s| !s.is_empty());
    if dirty { format!("{commit}+dirty") } else { commit }
}

/// Unix seconds as ISO 8601 UTC, `YYYY-MM-DDTHH:MM:SSZ`.
fn iso_time(secs: u64) -> String {
    let (y, m, d) = civil_from_days((secs / 86_400) as i64);
    let rem = secs % 86_400;
    format!(
        "{y:04}-{m:02}-{d:02}T{:02}:{:02}:{:02}Z",
        rem / 3600,
        (rem % 3600) / 60,
        rem % 60
    )
}

/// The ESP-IDF app version (sdkconfig.defaults) must be the crate version
/// and fit esp-idf-svc's 24-character `FirmwareInfo::version`, or every
/// OTA slot read fails with ESP_ERR_INVALID_SIZE.
fn check_app_version() {
    println!("cargo:rerun-if-changed=sdkconfig.defaults");
    let defaults = std::fs::read_to_string("sdkconfig.defaults")
        .expect("build.rs: cannot read sdkconfig.defaults");
    let ver = defaults
        .lines()
        .find_map(|l| l.trim().strip_prefix("CONFIG_APP_PROJECT_VER="))
        .map(|v| v.trim().trim_matches('"').to_string())
        .expect("build.rs: CONFIG_APP_PROJECT_VER missing from sdkconfig.defaults");
    let crate_ver = env!("CARGO_PKG_VERSION");
    assert_eq!(
        ver, crate_ver,
        "build.rs: CONFIG_APP_PROJECT_VER in sdkconfig.defaults ({ver}) must equal the crate version ({crate_ver})"
    );
    assert!(
        ver.len() <= 24,
        "build.rs: app version {ver} is longer than 24 characters"
    );
}

/// Unix seconds as mbedTLS wants a certificate validity: `YYYYMMDDHHMMSS`.
fn x509_time(secs: u64) -> String {
    let days = (secs / 86_400) as i64;
    let rem = secs % 86_400;
    let (y, m, d) = civil_from_days(days);
    format!(
        "{y:04}{m:02}{d:02}{:02}{:02}{:02}",
        rem / 3600,
        (rem % 3600) / 60,
        rem % 60
    )
}

/// Howard Hinnant's days-to-civil algorithm, for days since 1970-01-01.
fn civil_from_days(z: i64) -> (i64, u32, u32) {
    let z = z + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146_096) / 365;
    let y = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (if m <= 2 { y + 1 } else { y }, m, d)
}
