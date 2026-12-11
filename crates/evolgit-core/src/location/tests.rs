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

/// A plain UNC share keeps the strict rule of slice 1: a repeated separator before
/// the share's name is not the path it spells, and the refusal says the same words
/// as before. Only the WSL hosts tolerate it
/// (`a_doubled_separator_after_a_wsl_host_is_still_a_wsl_unc_path`, `T7`, `T8`).
#[test]
fn a_plain_unc_share_does_not_tolerate_a_doubled_separator() {
    for path in [
        r"\\server\\share\repo",
        r"\\server\\share",
        r"\\server\\\share\repo",
        r"\\server/\share\repo",
    ] {
        let error = parse_input_path(path).expect_err(path);
        assert!(
            error
                .to_string()
                .contains("expected an absolute Unix, drive, or UNC path"),
            "{path:?}: {error}"
        );
        // What it is has not changed: still a plain UNC path, never a distribution's.
        assert_eq!(
            classify_location_on(Host::Windows, path),
            LocationKind::OtherUnc,
            "{path:?}"
        );
    }
    // The share itself is still accepted in every spelling that has one.
    for path in [r"\\server\share\repo", r"\\server\share"] {
        assert_eq!(parse_input_path(path).unwrap().as_str(), path);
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

/// A server that only looks like the WSL ones, and a path with no distribution
/// name, stay plain UNC paths: the two exact host names and a following component
/// decide, never a prefix (`T7`, `T8`).
#[test]
fn a_host_that_only_looks_like_wsl_is_not_a_distribution() {
    for host in [Host::Windows, Host::Linux] {
        for path in [
            r"\\wsl.localhostX\Debian\home",
            r"\\server\wsl.localhost\Debian\home",
            r"\\wsl.localhost\",
            r"\\wsl.localhost",
            r"\\wsl$",
        ] {
            assert!(
                !matches!(
                    classify_location_on(host, path),
                    LocationKind::WslUnc { .. }
                ),
                "{host:?} {path:?}"
            );
        }
    }
}

#[test]
fn a_doubled_separator_after_a_wsl_host_is_still_a_wsl_unc_path() {
    // Spellings a hand-typed path or a copied one can produce: a doubled separator
    // after the host, repeated ones after the distribution's name and mixed `/` and
    // `\` below it. One path, one distribution, routed to that distribution's agent.
    for (path, distro, linux_path) in [
        (
            r"\\wsl.localhost\\Debian\home\u\dev",
            "Debian",
            "/home/u/dev",
        ),
        (r"\\wsl$\\Debian\home\u\dev", "Debian", "/home/u/dev"),
        (
            r"\\WSL.LocalHost\\debian\\home\\u\\dev",
            "debian",
            "/home/u/dev",
        ),
        (
            r"\\wsl.localhost\/Debian\home/u/dev",
            "Debian",
            "/home/u/dev",
        ),
        (
            r"\\wsl.localhost\Debian\\\home\u\dev",
            "Debian",
            "/home/u/dev",
        ),
        (r"\\\\wsl.localhost\Debian\home", "Debian", "/home"),
    ] {
        for host in [Host::Windows, Host::Linux] {
            assert_eq!(
                classify_location_on(host, path),
                LocationKind::WslUnc {
                    distro: distro.into()
                },
                "{host:?}: {path:?}"
            );
            // The enabled spelling of the distribution's name wins.
            assert_eq!(
                on(host, path, &["Debian", "Ubuntu"]).unwrap(),
                wsl("Debian", linux_path),
                "{host:?}: {path:?}"
            );
            // A distribution that is not enabled stays Windows Git's path.
            assert_eq!(on(host, path, &[]).unwrap(), native(path), "{host:?}");
        }
    }
    // `//host/share` is a UNC path only on Windows, where the doubled separator is
    // the same share.
    for (path, distro) in [
        ("//wsl.localhost//Debian/home/u/dev", "Debian"),
        ("//wsl$//debian/home/u/dev", "debian"),
        ("//wsl.localhost/\\Debian/home/u/dev", "Debian"),
    ] {
        assert_eq!(
            classify_location_on(Host::Windows, path),
            LocationKind::WslUnc {
                distro: distro.into()
            },
            "{path:?}"
        );
        assert_eq!(
            on(Host::Windows, path, &["Debian"]).unwrap(),
            wsl("Debian", "/home/u/dev"),
            "{path:?}"
        );
        assert_eq!(
            classify_location_on(Host::Linux, path),
            LocationKind::Native,
            "{path:?}"
        );
        assert_eq!(on(Host::Linux, path, &["Debian"]).unwrap(), native(path));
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

fn enabled(names: &[&str]) -> Vec<String> {
    names.iter().map(|name| (*name).into()).collect()
}

fn wsl(distro: &str, linux_path: &str) -> Route {
    Route::Wsl {
        distro: distro.into(),
        linux_path: linux_path.into(),
    }
}

fn native(path: &str) -> Route {
    Route::Native { path: path.into() }
}

#[test]
fn routes_enabled_wsl_unc_paths_to_the_distro() {
    let enabled = enabled(&["Debian", "Ubuntu-24.04"]);
    for (path, expected) in [
        (r"\\wsl$\Debian\home\u\repo", wsl("Debian", "/home/u/repo")),
        (
            r"\\wsl.localhost\Debian\home\u\repo",
            wsl("Debian", "/home/u/repo"),
        ),
        (r"\\WSL.LocalHost\Debian\a\b", wsl("Debian", "/a/b")),
        (r"\\WSL$\Debian\a", wsl("Debian", "/a")),
        (r"\\wsl$\Debian\home\u\", wsl("Debian", "/home/u")),
        // A doubled separator after the host names the same distribution and path.
        (
            r"\\wsl.localhost\\Debian\home\u\repo",
            wsl("Debian", "/home/u/repo"),
        ),
        (r"\\wsl$\\Debian\home", wsl("Debian", "/home")),
        (r"\\wsl$\Debian\", wsl("Debian", "/")),
        (r"\\wsl$\Debian", wsl("Debian", "/")),
        (
            r"\\wsl.localhost\Ubuntu-24.04\srv",
            wsl("Ubuntu-24.04", "/srv"),
        ),
        // The enabled spelling wins over the spelling typed in the path.
        (r"\\wsl$\DEBIAN\home", wsl("Debian", "/home")),
        (r"\\wsl$\ubuntu-24.04\x", wsl("Ubuntu-24.04", "/x")),
    ] {
        assert_eq!(route_location(path, &enabled), expected, "{path:?}");
    }
}

#[test]
fn routes_forward_slash_unc_only_on_windows() {
    let enabled = enabled(&["Debian"]);
    for path in [
        "//wsl$/Debian/home/u/repo",
        "//WSL.localhost/Debian/home/u/repo",
    ] {
        let expected = if cfg!(windows) {
            wsl("Debian", "/home/u/repo")
        } else {
            native(path)
        };
        assert_eq!(route_location(path, &enabled), expected, "{path:?}");
    }
}

#[test]
fn keeps_not_enabled_distros_native() {
    for path in [r"\\wsl$\Debian\home", r"\\wsl.localhost\Ubuntu\home"] {
        assert_eq!(route_location(path, &[]), native(path), "{path:?}");
        assert_eq!(
            route_location(path, &enabled(&["Fedora"])),
            native(path),
            "{path:?}"
        );
    }
    // A prefix of an enabled name is not that distro.
    assert_eq!(
        route_location(r"\\wsl$\Deb\home", &enabled(&["Debian"])),
        native(r"\\wsl$\Deb\home")
    );
}

#[test]
fn keeps_drive_posix_and_other_unc_paths_native() {
    let enabled = enabled(&["Debian"]);
    for path in [
        r"C:\repo",
        "D:/repo",
        "/home/u/repo",
        "/mnt/c/repo",
        "/Debian/home",
        r"\\server\share\repo",
        r"\\server\Debian\repo",
        r"\\wsl$",
        "//server/share/repo",
    ] {
        assert_eq!(route_location(path, &enabled), native(path), "{path:?}");
    }
}

fn on(host: Host, path: &str, names: &[&str]) -> Result<Route, CoreError> {
    route_location_on(host, path, &enabled(names))
}

#[test]
fn a_windows_host_refuses_bare_linux_paths_whatever_is_enabled() {
    for path in [
        "/home/user/dev/sample-repo",
        "/mnt/c/Users/user/evolGit",
        "/mnt/C/x",
        "/",
        "/Debian/home",
        "/tmp",
    ] {
        for names in [&[][..], &["Debian"][..]] {
            assert!(
                matches!(
                    on(Host::Windows, path, names),
                    Err(CoreError::LinuxPathOnWindows { .. })
                ),
                "{path:?}"
            );
        }
    }
}

/// A Windows host reads a leading `//` as a UNC path's forward-slash spelling, never
/// as a Unix root: the share refused in its `\\` spelling is refused here too, in the
/// same words, instead of being advised to be written as a WSL path (`T7`, `T8`).
#[test]
fn a_windows_host_refuses_a_forward_slash_unc_that_names_no_share() {
    for path in [
        "//server//share/repo",
        "//server//share",
        "//server///share/repo",
        "//server/\\share/repo",
        // No share at all, like `\\home`: it is not an absolute path on Windows.
        "//home",
        "//wsl.localhost",
        // Nothing after the leading `//`: a doubled or tripled separator names no
        // host, and a WSL host without a distribution names no share either.
        "//",
        "///",
        "//wsl.localhost/",
    ] {
        let error = on(Host::Windows, path, &["Debian"]).expect_err(path);
        assert!(
            matches!(error, CoreError::InvalidPath { .. }),
            "{path:?}: {error}"
        );
        assert_eq!(
            error.to_string(),
            "Invalid path: expected an absolute Unix, drive, or UNC path",
            "{path:?}"
        );
    }
    // A share, canonical or with a doubled separator after a WSL host, keeps its answer.
    for path in ["//server/share/repo", "//wsl.localhost//Debian/home/u"] {
        assert!(on(Host::Windows, path, &["Debian"]).is_ok(), "{path:?}");
    }
    // The other side of the boundary: a forward-slash share keeps its native answer,
    // a trailing doubled separator included, because it still names a share.
    for path in ["//home/user/repo", "//server/share//"] {
        assert_eq!(
            on(Host::Windows, path, &["Debian"]).unwrap(),
            native(path),
            "{path:?}"
        );
    }
    // A Linux host keeps every `//` path a local one, as slice 1 did.
    for path in ["//server//share/repo", "//home", "//wsl.localhost"] {
        assert_eq!(
            on(Host::Linux, path, &[]).unwrap(),
            native(path),
            "{path:?}"
        );
    }
}

#[test]
fn the_linux_path_error_explains_how_to_write_the_path() {
    let Err(error) = on(Host::Windows, "/home/user/dev/sample-repo", &["Debian"]) else {
        panic!("a bare Linux path must be refused");
    };
    assert_eq!(error.code(), "linux_path_on_windows");
    let message = error.to_string();
    assert!(
        message.contains(r"\\wsl.localhost\<distro>\home\user\dev\sample-repo"),
        "{message}"
    );
    assert!(message.contains("/home/user/dev/sample-repo"), "{message}");
}

#[test]
fn a_windows_host_still_routes_drive_and_unc_paths() {
    let names = ["Debian"];
    for path in [
        r"C:\Users\user\evolGit",
        "D:/repo",
        r"\\server\share\repo",
        "//server/share/repo",
        // Not enabled: the slice 1 behaviour, Windows Git over the UNC path.
        r"\\wsl$\Ubuntu\home",
    ] {
        assert_eq!(
            on(Host::Windows, path, &names).unwrap(),
            native(path),
            "{path:?}"
        );
    }
    assert_eq!(
        on(Host::Windows, r"\\wsl.localhost\Debian\home\u\repo", &names).unwrap(),
        wsl("Debian", "/home/u/repo")
    );
}

#[test]
fn a_linux_host_keeps_linux_paths_native_as_in_slice_1() {
    for path in ["/home/u/repo", "/mnt/c/repo", "/", "//home"] {
        assert_eq!(
            on(Host::Linux, path, &["Debian"]).unwrap(),
            native(path),
            "{path:?}"
        );
        assert_eq!(
            on(Host::Linux, path, &[]).unwrap(),
            route_location(path, &[])
        );
    }
}

#[test]
fn a_windows_mount_seen_through_wsl_unc_keeps_the_slow_mount_warning() {
    let names = ["Debian"];
    for unc in [
        r"\\wsl.localhost\Debian\mnt\c\Users\user\evolGit",
        r"\\wsl$\Debian\mnt\c\Users\user\evolGit",
        r"\\WSL$\debian\mnt\c",
    ] {
        let Route::Wsl { distro, linux_path } = on(Host::Windows, unc, &names).unwrap() else {
            panic!("{unc:?} must go to the agent");
        };
        assert_eq!(distro, "Debian");
        assert!(linux_path.starts_with("/mnt/c"), "{linux_path}");
        // What the agent, a Linux host, says about that path.
        assert_eq!(
            warnings(classify_location(&linux_path)),
            vec![LocationWarning::SlowWindowsMount],
            "{linux_path}"
        );
    }
    // Only a single drive letter is a Windows mount.
    assert!(warnings(classify_location("/mnt/cc/x")).is_empty());
}

#[test]
fn the_injected_host_decides_whether_forward_slash_unc_is_unc() {
    for path in [
        "//wsl$/Debian/home/u/repo",
        "//WSL.localhost/Debian/home/u/repo",
    ] {
        assert_eq!(
            classify_location_on(Host::Windows, path),
            LocationKind::WslUnc {
                distro: "Debian".into()
            },
            "{path:?}"
        );
        assert_eq!(
            classify_location_on(Host::Linux, path),
            LocationKind::Native,
            "{path:?}"
        );
        assert_eq!(
            on(Host::Windows, path, &["Debian"]).unwrap(),
            wsl("Debian", "/home/u/repo"),
            "{path:?}"
        );
        assert_eq!(
            on(Host::Linux, path, &["Debian"]).unwrap(),
            native(path),
            "{path:?}"
        );
    }
    // Backslash UNC is UNC on any host; another host name stays a plain path.
    assert_eq!(
        classify_location_on(Host::Linux, r"\\wsl$\Debian\repo"),
        LocationKind::WslUnc {
            distro: "Debian".into()
        }
    );
    assert_eq!(
        classify_location_on(Host::Windows, "//server/share/repo"),
        LocationKind::Native
    );
    assert_eq!(
        classify_location_on(Host::Windows, r"\\server\share\repo"),
        LocationKind::OtherUnc
    );
}
