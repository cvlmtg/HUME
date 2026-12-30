use super::*;

/// `path` with every symlink resolved: a temp dir can sit under one, as
/// macOS's `/var` does.
fn canonical(path: &Path) -> PathBuf {
    crate::path::AbsolutePath::canonicalize(path)
        .unwrap()
        .to_path_buf()
}

#[test]
fn runtime_dir_respects_hume_runtime() {
    let tmp = tempfile::tempdir().unwrap();
    let rt = tmp.path().to_string_lossy().into_owned();
    let result = runtime_dir_with(
        |k| match k {
            "HUME_RUNTIME" => Some(rt.clone()),
            _ => None,
        },
        None,
    );
    assert_eq!(result, Some(tmp.path().to_path_buf()));
}

#[test]
fn runtime_dir_hume_runtime_wins_over_exe() {
    let exe_tmp = tempfile::tempdir().unwrap();
    std::fs::create_dir(exe_tmp.path().join("runtime")).unwrap();
    std::fs::write(exe_tmp.path().join("hume"), "").unwrap();
    let override_tmp = tempfile::tempdir().unwrap();
    let override_str = override_tmp.path().to_string_lossy().into_owned();

    let result = runtime_dir_with(
        |k| match k {
            "HUME_RUNTIME" => Some(override_str.clone()),
            _ => None,
        },
        Some(&exe_tmp.path().join("hume")),
    );
    assert_eq!(result, Some(override_tmp.path().to_path_buf()));
}

#[test]
fn runtime_dir_falls_back_to_exe_relative_runtime() {
    // Portable/archive layout: hume(.exe) sits next to runtime/ (nightly zips).
    let tmp = tempfile::tempdir().unwrap();
    std::fs::create_dir(tmp.path().join("runtime")).unwrap();
    std::fs::write(tmp.path().join("hume"), "").unwrap();

    let result = runtime_dir_with(|_| None, Some(&tmp.path().join("hume")));
    assert_eq!(result, Some(canonical(&tmp.path().join("runtime"))));
}

#[test]
fn runtime_dir_of_a_cargo_build_is_its_checkouts() {
    for build in ["target/debug", "target/x86_64-unknown-linux-gnu/release"] {
        let checkout = tempfile::tempdir().unwrap();
        std::fs::create_dir(checkout.path().join("runtime")).unwrap();
        let exe_dir = checkout.path().join(build);
        std::fs::create_dir_all(&exe_dir).unwrap();
        std::fs::write(exe_dir.join("hume"), "").unwrap();

        let result = runtime_dir_with(|_| None, Some(&exe_dir.join("hume")));
        assert_eq!(
            result,
            Some(canonical(&checkout.path().join("runtime"))),
            "{build}"
        );
    }
}

#[test]
fn a_runtime_in_the_startup_cwd_is_not_the_runtime_dir() {
    let exe_tmp = tempfile::tempdir().unwrap();
    std::fs::write(exe_tmp.path().join("hume"), "").unwrap();
    let cwd = tempfile::tempdir().unwrap();
    std::fs::create_dir(cwd.path().join("runtime")).unwrap();

    let dirs = Dirs::resolve(
        |_| None,
        Some(exe_tmp.path().join("hume")),
        Some(cwd.path().to_path_buf()),
        PathBuf::from("scratch"),
        None,
    )
    .unwrap();
    assert_eq!(dirs.runtime, None);
}

#[test]
fn resolve_joins_a_relative_tmp_onto_the_startup_cwd() {
    let cwd = tempfile::tempdir().unwrap();
    let dirs = Dirs::resolve(
        |_| None,
        None,
        Some(cwd.path().to_path_buf()),
        PathBuf::from("scratch"),
        None,
    )
    .unwrap();
    assert_eq!(dirs.tmp, Some(cwd.path().join("scratch")));
}

#[test]
fn resolve_rejects_a_relative_runtime() {
    let cwd = tempfile::tempdir().unwrap();
    let result = Dirs::resolve(
        |k| match k {
            "HUME_RUNTIME" => Some("rt".to_string()),
            _ => None,
        },
        None,
        Some(cwd.path().to_path_buf()),
        PathBuf::from("scratch"),
        None,
    );
    assert_eq!(result, Err(DirsError::Relative(PathBuf::from("rt"))));
}

#[test]
fn resolve_keeps_absolute_runtime_and_tmp_as_they_are() {
    let cwd = tempfile::tempdir().unwrap();
    let rt = tempfile::tempdir().unwrap();
    let tmp = tempfile::tempdir().unwrap();
    let rt_str = rt.path().to_string_lossy().into_owned();
    let dirs = Dirs::resolve(
        |k| match k {
            "HUME_RUNTIME" => Some(rt_str.clone()),
            _ => None,
        },
        None,
        Some(cwd.path().to_path_buf()),
        tmp.path().to_path_buf(),
        None,
    )
    .unwrap();
    assert_eq!(dirs.runtime, Some(rt.path().to_path_buf()));
    assert_eq!(dirs.tmp, Some(tmp.path().to_path_buf()));
}

#[test]
fn resolve_without_a_cwd_leaves_a_relative_tmp_as_given() {
    let dirs = Dirs::resolve(|_| None, None, None, PathBuf::from("scratch"), None).unwrap();
    assert_eq!(dirs.tmp, Some(PathBuf::from("scratch")));
}

#[test]
fn resolve_rejects_a_runtime_that_is_the_data_dir() {
    let base = tempfile::tempdir().unwrap();
    let base_str = base.path().to_string_lossy().into_owned();
    let data = base.path().join("hume");
    let data_str = data.to_string_lossy().into_owned();
    let result = Dirs::resolve(
        |k| match k {
            "XDG_DATA_HOME" | "LOCALAPPDATA" => Some(base_str.clone()),
            "HUME_RUNTIME" => Some(data_str.clone()),
            _ => None,
        },
        None,
        None,
        PathBuf::from("scratch"),
        None,
    );
    assert_eq!(result, Err(DirsError::RuntimeIsDataDir(data)));
}

#[cfg(unix)]
mod unix;
#[cfg(windows)]
mod windows;
