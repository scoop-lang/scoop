use std::{fs, path::PathBuf};

use anyhow::{Context, Result, ensure};
use clap::Args;
use scoop_identity::ConeCoordinate;
use serde_json::json;

use crate::{project, templates::Template, tools};

#[derive(Args)]
pub struct New {
    /// New project directory; it must not exist.
    path: PathBuf,
    #[arg(long)]
    group: String,
    /// Cone name; defaults to the directory name.
    #[arg(long)]
    name: Option<String>,
    /// HarmonyOS bundleName; defaults to <group>.<name>.
    #[arg(long)]
    bundle_id: Option<String>,
    /// Counter uses ArkTS controls; ui uses Scoop controls in an XComponent.
    #[arg(long, value_enum, default_value_t = Template::Counter)]
    template: Template,
}

fn valid_bundle(value: &str) -> bool {
    (7..=127).contains(&value.len())
        && value.contains('.')
        && value.split('.').all(|part| {
            part.as_bytes().first().is_some_and(u8::is_ascii_alphabetic)
                && part
                    .bytes()
                    .all(|byte| byte.is_ascii_alphanumeric() || byte == b'_')
        })
}

pub fn create(args: New) -> Result<()> {
    let directory = std::path::absolute(args.path)?;
    let name = args
        .name
        .as_deref()
        .or_else(|| directory.file_name()?.to_str())
        .context("supply --name for a directory without a UTF-8 name")?;
    let coordinate = ConeCoordinate::new(&args.group, name, "0.1.0")?;
    let bundle = args
        .bundle_id
        .unwrap_or_else(|| format!("{}.{name}", coordinate.group()));
    ensure!(
        valid_bundle(&bundle),
        "invalid HarmonyOS bundleName {bundle:?}; use --bundle-id with 7–127 ASCII letters, digits, underscores and dots; each segment starts with a letter"
    );
    let mut manifest = include_str!("../templates/Cone.toml.in")
        .replace("__GROUP__", coordinate.group())
        .replace("__NAME__", name);
    if args.template == Template::Ui {
        manifest.push_str(include_str!("../templates/ui/Cone.toml.inc"));
    }
    scoop_manifest::parse_cone_manifest(&manifest, &[])?;
    let package = coordinate
        .group()
        .split('.')
        .map(|part| format!("`{part}`"))
        .collect::<Vec<_>>()
        .join(".");
    let source = args.template.source().replace("__PACKAGE__", &package);
    let local = serde_json::to_vec_pretty(&tools::Local::current()?)?;
    fs::create_dir_all(
        directory
            .parent()
            .context("destination must name a directory")?,
    )?;
    // create_dir rejects existing files and directories on every host.
    fs::create_dir(&directory)
        .with_context(|| format!("create new project {}", directory.display()))?;
    for (relative, contents) in [
        ("Cone.toml", manifest.as_str()),
        ("src/app.scoop", source.as_str()),
        (
            ".gitignore",
            "/target/\n/hmos/scoop.local.json\n/hmos/local.properties\n/hmos/.hvigor/\n/hmos/node_modules/\n/hmos/oh_modules/\n/hmos/build/\n/hmos/entry/.scoop/\n/hmos/entry/.cxx/\n/hmos/entry/build/\n/hmos/entry/oh_modules/\n/hmos/entry/libs/\n",
        ),
        (
            "hmos/hvigorfile.ts",
            "import { appTasks } from '@ohos/hvigor-ohos-plugin';\nexport default { system: appTasks, plugins: [] };\n",
        ),
        (
            "hmos/entry/hvigorfile.ts",
            "import { hapTasks } from '@ohos/hvigor-ohos-plugin';\nimport { scoopPlugin } from '../scoop.generated';\nexport default { system: hapTasks, plugins: [scoopPlugin()] };\n",
        ),
        (
            "hmos/AppScope/resources/base/media/app_icon.svg",
            include_str!("../templates/app_icon.svg"),
        ),
    ] {
        tools::write_file(&directory.join(relative), contents.as_bytes())?;
    }
    for (relative, contents) in args.template.files() {
        tools::write_file(
            &directory.join(relative),
            contents.replace("__PACKAGE__", &package).as_bytes(),
        )?;
    }
    let native_arguments = if args.template == Template::Ui {
        "-DOHOS_STL=c++_shared"
    } else {
        "-DOHOS_STL=none"
    };
    let permissions = if args.template == Template::Ui {
        json!([{"name":"ohos.permission.VIBRATE"}])
    } else {
        json!([])
    };
    for (relative, contents) in [
        (
            "hvigor/hvigor-config.json5",
            json!({"modelVersion":"5.0.0","dependencies":{}}),
        ),
        (
            "oh-package.json5",
            json!({"modelVersion":"5.0.0","name":name,"version":"0.1.0","dependencies":{}}),
        ),
        (
            "build-profile.json5",
            json!({
                "app": {"signingConfigs":[],"products":[{"name":"default","compatibleSdkVersion":"26.0.0","targetSdkVersion":"26.0.1","runtimeOS":"HarmonyOS"}],"buildModeSet":[{"name":"debug"},{"name":"release"}]},
                "modules":[{"name":"entry","srcPath":"./entry","targets":[{"name":"default","applyToProducts":["default"]}]}]
            }),
        ),
        (
            "entry/build-profile.json5",
            json!({"apiType":"stageMode","buildOption":{"externalNativeOptions":{"path":"./src/main/cpp/CMakeLists.txt","arguments":native_arguments,"abiFilters":["arm64-v8a"]}},"targets":[{"name":"default"}]}),
        ),
        (
            "entry/oh-package.json5",
            json!({"modelVersion":"5.0.0","name":"entry","version":"0.1.0","dependencies":{"libscoop_bridge.so":"file:./src/main/cpp/types/libscoop_bridge"}}),
        ),
        (
            "entry/src/main/cpp/types/libscoop_bridge/oh-package.json5",
            json!({"name":"libscoop_bridge.so","version":"0.1.0","types":"./index.d.ts"}),
        ),
        (
            "AppScope/app.json5",
            json!({"app":{"bundleName":bundle,"vendor":coordinate.group(),"versionCode":1000000,"versionName":"0.1.0","icon":"$media:app_icon","label":"$string:app_name"}}),
        ),
        (
            "AppScope/resources/base/element/string.json",
            json!({"string":[{"name":"app_name","value":name}]}),
        ),
        (
            "entry/src/main/module.json5",
            json!({"module":{
                "name":"entry","type":"entry","mainElement":"EntryAbility","deviceTypes":["phone","tablet"],"deliveryWithInstall":true,"installationFree":false,"pages":"$profile:main_pages",
                "requestPermissions": permissions,
                "abilities":[{"name":"EntryAbility","srcEntry":"./ets/entryability/EntryAbility.ets","exported":true,"label":"$string:app_name","icon":"$media:app_icon","startWindowIcon":"$media:app_icon","startWindowBackground":"$color:start_window_background","skills":[{"entities":["entity.system.home"],"actions":["ohos.want.action.home"]}]}]
            }}),
        ),
        (
            "entry/src/main/resources/base/profile/main_pages.json",
            json!({"src":["pages/Index"]}),
        ),
        (
            "entry/src/main/resources/base/element/color.json",
            json!({"color":[{"name":"start_window_background","value":"#f5f7fc"}]}),
        ),
    ] {
        tools::write_file(
            &directory.join("hmos").join(relative),
            &serde_json::to_vec_pretty(&contents)?,
        )?;
    }
    tools::write_file(&directory.join("hmos/scoop.local.json"), &local)?;
    project::generate(&directory.join("Cone.toml"), &directory.join("hmos"))?;
    println!("{}", directory.join("hmos").display());
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bundle_identifiers_follow_harmonyos_rules() {
        for name in ["dev.example.app", "com.example.My_App2"] {
            assert!(valid_bundle(name));
        }
        for name in [
            "app",
            "a.b",
            "dev.example.my-app",
            "dev..app",
            "dev.3app.test",
            "dev.鸿蒙.app",
        ] {
            assert!(!valid_bundle(name));
        }
        assert!(!valid_bundle(&format!("dev.{}", "a".repeat(124))));
    }
}
