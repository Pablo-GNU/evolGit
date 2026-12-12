use super::*;

#[test]
fn accepts_absolute_path_forms_and_removes_outer_syntax() {
    for (raw, expected) in [
        (" /home/dev/repo ", "/home/dev/repo"),
        ("  \"/repo with spaces\"  ", "/repo with spaces"),
        ("'/repo with trailing space '", "/repo with trailing space "),
        (r"  C:\repo  ", r"C:\repo"),
        ("D:/repo", "D:/repo"),
        (r"\\server\share\repo", r"\\server\share\repo"),
        (r"\\?\C:\repo", r"C:\repo"),
    ] {
        assert_eq!(parse_input_path(raw).unwrap().as_str(), expected, "{raw:?}");
    }
}

#[test]
fn rejects_empty_relative_and_nul_paths() {
    for raw in [
        "",
        "   ",
        "\"\"",
        "''",
        "\"  \"",
        "\"\"/repo\"\"",
        "/repo\0",
        "repo",
        "./repo",
        "../repo",
        "C:repo",
        r"\repo",
        r"\\server",
        r"\\server\",
        r"\\?\repo",
    ] {
        assert!(
            matches!(parse_input_path(raw), Err(CoreError::InvalidPath { .. })),
            "{raw:?}"
        );
    }
}

#[test]
fn classifies_native_unc_wsl_and_windows_mounts() {
    for path in [
        "/repo",
        "C:/repo",
        r"C:\repo",
        "/mnt/shared/repo",
        "/mnt/1/repo",
        "/mnt/copy",
    ] {
        assert_eq!(classify_location(path), LocationKind::Native, "{path:?}");
    }
    assert_eq!(
        classify_location(r"\\server\share\repo"),
        LocationKind::OtherUnc
    );
    assert_eq!(
        classify_location(r"\\wsl$\Debian\repo"),
        LocationKind::WslUnc {
            distro: "Debian".into()
        }
    );
    assert_eq!(
        classify_location(r"\\WSL.LocalHost\Ubuntu"),
        LocationKind::WslUnc {
            distro: "Ubuntu".into()
        }
    );
    assert_eq!(
        classify_location(r"\\WSL$\Debian"),
        LocationKind::WslUnc {
            distro: "Debian".into()
        }
    );
    for path in [
        "//wsl$/Debian/home/u/repo",
        "//WSL.localhost/Debian/home/u/repo",
    ] {
        // Forward slashes are a valid local path anywhere but Windows.
        let expected = if cfg!(windows) {
            LocationKind::WslUnc {
                distro: "Debian".into(),
            }
        } else {
            LocationKind::Native
        };
        assert_eq!(classify_location(path), expected, "{path:?}");
    }
    assert_eq!(
        classify_location("//server/share/repo"),
        LocationKind::Native
    );
    assert_eq!(classify_location(r"\\wsl$"), LocationKind::OtherUnc);
    for path in ["/mnt/c", "/mnt/c/repo", "/mnt/Z/repo"] {
        assert_eq!(
            classify_location(path),
            LocationKind::WindowsMountedInWsl,
            "{path:?}"
        );
    }
}

#[test]
fn derives_location_warnings() {
    for (kind, expected) in [
        (LocationKind::Native, vec![]),
        (LocationKind::OtherUnc, vec![]),
        (
            LocationKind::WindowsMountedInWsl,
            vec![LocationWarning::SlowWindowsMount],
        ),
        (
            LocationKind::WslUnc {
                distro: "Debian".into(),
            },
            vec![LocationWarning::WslUncPath {
                distro: "Debian".into(),
            }],
        ),
    ] {
        assert_eq!(warnings(kind), expected);
    }
}
