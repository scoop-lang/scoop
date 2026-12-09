use super::*;
use files::Files;
use scoop_manifest::NativeIncludeFlag;
use toml::{Table, Value};

pub(super) fn rewrite(table: &mut Table, files: &Files) -> PmResult<()> {
    if let Some(cone) = table.get_mut("cone") {
        field(cone, "readme", files)?;
    }
    if let Some(windows) = table.get_mut("windows") {
        field(windows, "rc", files)?;
    }
    for key in ["sources", "examples", "test-cones"] {
        paths(table.get_mut(key), files)?;
    }
    if let Some(test) = table.get_mut("test") {
        paths(test.get_mut("sources"), files)?;
    }
    if let Some(native) = table.get_mut("native") {
        for key in ["sources", "include"] {
            paths(native.get_mut(key), files)?;
        }
        if let Some(swift) = native.get_mut("swift").and_then(Value::as_array_mut) {
            for entry in swift {
                field(entry, "package", files)?;
                paths(entry.get_mut("inputs"), files)?;
            }
        }
        if let Some(libs) = native.get_mut("libraries").and_then(Value::as_array_mut) {
            for library in libs {
                if let Some(map) = library.get_mut("files").and_then(Value::as_table_mut) {
                    for (target, value) in map.iter_mut() {
                        rewrite_path(value, files)
                            .map_err(|e| error(format!("static library for {target}: {e}")))?;
                    }
                }
            }
        }
        for field in ["c_flags", "cxx_flags", "objc_flags"] {
            if let Some(args) = native.get_mut(field).and_then(Value::as_array_mut) {
                flags(args, files)?;
            }
        }
    }
    Ok(())
}

fn paths(array: Option<&mut Value>, files: &Files) -> PmResult<()> {
    if let Some(list) = array.and_then(Value::as_array_mut) {
        for item in list {
            if item.is_str() {
                rewrite_path(item, files)?;
            } else {
                field(item, "path", files)?;
            }
        }
    }
    Ok(())
}

fn field(item: &mut Value, name: &str, files: &Files) -> PmResult<()> {
    if let Some(path) = item.get_mut(name) {
        rewrite_path(path, files)?;
    }
    Ok(())
}

fn rewrite_path(value: &mut Value, files: &Files) -> PmResult<()> {
    let path = value
        .as_str()
        .ok_or_else(|| error("expected a package input path"))?;
    *value = Value::from(files.portable_path(path)?);
    Ok(())
}

fn flags(args: &mut Vec<Value>, files: &Files) -> PmResult<()> {
    let original = std::mem::take(args);
    let mut arguments = original.iter().filter_map(Value::as_str);
    while let Some(arg) = arguments.next() {
        if let Some((kind, path)) = NativeIncludeFlag::split(arg) {
            let path = if path.is_empty() {
                arguments
                    .next()
                    .ok_or_else(|| error(format!("{arg} needs a path")))?
            } else {
                path
            };
            args.push(Value::from(kind.argument()));
            args.push(Value::from(files.portable_path(path)?));
        } else {
            args.push(Value::from(arg));
        }
    }
    Ok(())
}
