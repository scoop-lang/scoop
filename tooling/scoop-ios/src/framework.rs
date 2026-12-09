use std::{
    env, fs,
    path::{Path, PathBuf},
    process::Command,
    time::SystemTime,
};

use anyhow::{Context, Result, bail};
use rustix::fs::{CWD, RenameFlags, renameat_with};
use serde::Serialize;

use crate::tools;

const MODULE_MAP: &str =
    "framework module ScoopApp {\n  header \"scoop_app.h\"\n  header \"AppApi.h\"\n  export *\n}\n";
const CONTENTS: [&str; 5] = [
    "ScoopApp",
    "Headers/scoop_app.h",
    "Headers/AppApi.h",
    "Modules/module.modulemap",
    "Info.plist",
];

fn setting(key: &str) -> Result<String> {
    env::var(key).with_context(|| format!("missing Xcode build setting {key}"))
}

pub fn build(manifest: &Path) -> Result<()> {
    let (target, platform) = match setting("PLATFORM_NAME")?.as_str() {
        "iphoneos" => ("aarch64-apple-ios", "iPhoneOS"),
        "iphonesimulator" => ("aarch64-apple-ios-sim", "iPhoneSimulator"),
        value => bail!("unsupported iOS platform {value}"),
    };
    let profile = match setting("CONFIGURATION")?.as_str() {
        "Debug" => "debug",
        "Release" => "release",
        value => bail!("unsupported Xcode configuration {value}"),
    };
    let sysroot = PathBuf::from(setting("SCOOP_SYSROOT")?);
    let temporary = PathBuf::from(setting("TARGET_TEMP_DIR")?).join("scoop");
    let binary = temporary.join("ScoopApp");
    let minimum = setting("IPHONEOS_DEPLOYMENT_TARGET")?;
    let mut command = Command::new(tools::driver()?);
    command
        .arg("--sysroot")
        .arg(&sysroot)
        .arg("build")
        .arg(manifest)
        .args([
            "--target",
            target,
            "--profile",
            profile,
            "--ios-deployment-target",
            &minimum,
            "--native-sysroot",
            &setting("SDKROOT")?,
            "--install-name",
            "@rpath/ScoopApp.framework/ScoopApp",
            "-o",
        ])
        .arg(&binary);
    if let Err(error) = tools::run(&mut command) {
        if !sysroot
            .join("lib")
            .join(target)
            .join("scoop.core.slib")
            .is_file()
        {
            return Err(error)
                .with_context(|| format!("missing {target} libraries in {}: run `scoop-install component add ios` for this toolchain", sysroot.display()));
        }
        return Err(error);
    }

    let toolchain = PathBuf::from(setting("SCOOP_TOOLCHAIN_ROOT")?);
    let headers = toolchain.join("share/scoop/include/scoop_app.h");
    let headers = if headers.is_file() {
        headers
    } else {
        toolchain.join("include/scoop_app.h")
    };
    let bridge = PathBuf::from(setting("SRCROOT")?).join("Bridge/AppApi.h");
    let metadata = FrameworkInfo {
        bundle_id: format!("{}.scoop", setting("PRODUCT_BUNDLE_IDENTIFIER")?),
        platform,
        minimum,
        version: setting("MARKETING_VERSION")?,
        build: setting("CURRENT_PROJECT_VERSION")?,
    };
    let products = PathBuf::from(setting("BUILT_PRODUCTS_DIR")?);
    assemble(
        &products,
        &temporary,
        [&binary, &headers, &bridge],
        &metadata,
    )
}

#[derive(Serialize)]
struct FrameworkInfo<'a> {
    bundle_id: String,
    platform: &'a str,
    minimum: String,
    version: String,
    build: String,
}

#[derive(Serialize)]
struct Input<'a> {
    path: &'a Path,
    size: u64,
    modified: SystemTime,
}

impl<'a> Input<'a> {
    fn read(path: &'a Path) -> Result<Self> {
        let info = fs::metadata(path)
            .with_context(|| format!("read framework input {}", path.display()))?;
        Ok(Self {
            path,
            size: info.len(),
            modified: info.modified()?,
        })
    }
}

fn assemble(
    products: &Path,
    temporary: &Path,
    inputs: [&Path; 3],
    info: &FrameworkInfo,
) -> Result<()> {
    let output = products.join("ScoopApp.framework");
    let record = temporary.join("framework-inputs.json");
    let facts = inputs
        .iter()
        .map(|p| Input::read(p))
        .collect::<Result<Vec<_>>>()?;
    let state = serde_json::to_vec(&(2, &output, facts, info))?;
    if tools::read_optional(&record)?.as_deref() == Some(&state)
        && CONTENTS.iter().all(|p| output.join(p).is_file())
    {
        return Ok(());
    }
    fs::create_dir_all(products)?;
    let stage = tempfile::tempdir_in(products)?;
    let candidate = stage.path().join("ScoopApp.framework");
    fs::create_dir_all(candidate.join("Headers"))?;
    fs::create_dir(candidate.join("Modules"))?;
    for (source, dest) in inputs.iter().zip(CONTENTS) {
        fs::copy(source, candidate.join(dest))
            .with_context(|| format!("copy {}", source.display()))?;
    }
    // Xcode's Embed & Sign preserves an existing identifier. Let it use the framework's plist.
    tools::run(
        Command::new("/usr/bin/codesign")
            .arg("--remove-signature")
            .arg(candidate.join("ScoopApp")),
    )?;
    fs::write(candidate.join("Modules/module.modulemap"), MODULE_MAP)?;
    let mut plist = plist::Dictionary::new();
    for (key, value) in [
        ("CFBundleExecutable", "ScoopApp"),
        ("CFBundleName", "ScoopApp"),
        ("CFBundlePackageType", "FMWK"),
        ("CFBundleInfoDictionaryVersion", "6.0"),
        ("CFBundleIdentifier", &info.bundle_id),
        ("MinimumOSVersion", &info.minimum),
        ("CFBundleShortVersionString", &info.version),
        ("CFBundleVersion", &info.build),
    ] {
        plist.insert(key.into(), value.into());
    }
    plist.insert(
        "CFBundleSupportedPlatforms".into(),
        plist::Value::Array(vec![info.platform.into()]),
    );
    plist::Value::Dictionary(plist).to_file_xml(candidate.join("Info.plist"))?;
    if output.try_exists()? {
        renameat_with(CWD, &candidate, CWD, &output, RenameFlags::EXCHANGE)?;
    } else {
        fs::rename(candidate, &output)?;
    }
    tools::write_file(&record, &state)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn packages_incrementally_and_uses_the_framework_identifier_when_signed() -> Result<()> {
        let root = tempfile::tempdir()?;
        let products = root.path().join("Products");
        let binary = root.path().join("ScoopApp");
        let public = root.path().join("scoop_app.h");
        let bridge = root.path().join("AppApi.h");
        tools::run(
            Command::new("xcrun")
                .args([
                    "--sdk",
                    "iphonesimulator",
                    "clang",
                    "-target",
                    "arm64-apple-ios17.0-simulator",
                    "-dynamiclib",
                    "-Wl,-adhoc_codesign",
                    "-x",
                    "c",
                    "/dev/null",
                    "-o",
                ])
                .arg(&binary),
        )?;
        fs::write(&public, "int scoop_app_init(void);")?;
        fs::write(&bridge, "int step(void);")?;
        let inputs = [binary.as_path(), public.as_path(), bridge.as_path()];
        let info = FrameworkInfo {
            bundle_id: "dev.example.counter.scoop".into(),
            platform: "iPhoneSimulator",
            minimum: "17.0".into(),
            version: "1.0".into(),
            build: "1".into(),
        };
        assemble(&products, root.path(), inputs, &info)?;
        let framework = products.join("ScoopApp.framework");
        let embedded_binary = framework.join("ScoopApp");
        let modified = fs::metadata(&embedded_binary)?.modified()?;
        assemble(&products, root.path(), inputs, &info)?;
        assert_eq!(fs::metadata(&embedded_binary)?.modified()?, modified);

        fs::write(&bridge, "long current_step(void);")?;
        assemble(&products, root.path(), inputs, &info)?;
        assert_eq!(
            fs::read_to_string(framework.join("Headers/AppApi.h"))?,
            "long current_step(void);"
        );
        let plist = plist::Value::from_file(framework.join("Info.plist"))?;
        assert_eq!(
            plist.as_dictionary().unwrap()["MinimumOSVersion"].as_string(),
            Some("17.0")
        );
        tools::run(
            Command::new("/usr/bin/codesign")
                .args([
                    "--force",
                    "--sign",
                    "-",
                    "--preserve-metadata=identifier,entitlements,flags",
                ])
                .arg(&framework),
        )?;
        let signature = Command::new("/usr/bin/codesign")
            .args(["-d", "--verbose=2"])
            .arg(&framework)
            .output()?;
        assert!(signature.status.success());
        assert!(
            String::from_utf8(signature.stderr)?
                .lines()
                .any(|line| line == "Identifier=dev.example.counter.scoop")
        );
        Ok(())
    }
}
