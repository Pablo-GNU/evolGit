use super::*;

fn utf16le(text: &str, bom: bool) -> Vec<u8> {
    let mut bytes = if bom { vec![0xFF, 0xFE] } else { Vec::new() };
    for unit in text.encode_utf16() {
        bytes.extend_from_slice(&unit.to_le_bytes());
    }
    bytes
}

const SINGLE: &str = "  NAME      STATE           VERSION\r\n* Debian    Running         2\r\n";

fn dist(
    name: &str,
    state: DistributionState,
    raw: &str,
    version: u8,
    default: bool,
) -> Distribution {
    Distribution {
        name: name.into(),
        state,
        state_raw: raw.into(),
        wsl_version: version,
        is_default: default,
    }
}

#[test]
fn decodes_utf16le_with_bom() {
    assert_eq!(decode_wsl_output(&utf16le(SINGLE, true)).unwrap(), SINGLE);
}

#[test]
fn decodes_utf16le_without_bom() {
    assert_eq!(decode_wsl_output(&utf16le(SINGLE, false)).unwrap(), SINGLE);
}

#[test]
fn decodes_utf16le_with_non_ascii_text() {
    let text = "  NOMBRE      ESTADO          VERSIÓN\r\n";
    assert_eq!(decode_wsl_output(&utf16le(text, false)).unwrap(), text);
    assert_eq!(decode_wsl_output(&utf16le(text, true)).unwrap(), text);
}

#[test]
fn decodes_utf8_with_and_without_bom() {
    assert_eq!(decode_wsl_output(SINGLE.as_bytes()).unwrap(), SINGLE);
    let mut with_bom = vec![0xEF, 0xBB, 0xBF];
    with_bom.extend_from_slice(SINGLE.as_bytes());
    assert_eq!(decode_wsl_output(&with_bom).unwrap(), SINGLE);
    assert_eq!(decode_wsl_output(b"").unwrap(), "");
}

#[test]
fn decode_rejects_invalid_sequences_without_panicking() {
    // Odd length UTF-16, lone surrogates, invalid UTF-8, and a bare BOM prefix.
    let mut odd = utf16le(SINGLE, true);
    odd.pop();
    assert_eq!(decode_wsl_output(&odd), Err(WslParseError::InvalidUtf16));
    let lone_surrogate = [0xFF, 0xFE, b'a', 0x00, 0x00, 0xD8, b'b', 0x00];
    assert_eq!(
        decode_wsl_output(&lone_surrogate),
        Err(WslParseError::InvalidUtf16)
    );
    assert_eq!(
        decode_wsl_output(&[b'a', 0xFF, 0xC3, 0x28]),
        Err(WslParseError::InvalidUtf8)
    );
    let mut truncated_utf16 = utf16le(SINGLE, false);
    truncated_utf16.pop();
    assert_eq!(
        decode_wsl_output(&truncated_utf16),
        Err(WslParseError::InvalidUtf16)
    );
}

#[test]
fn parses_the_single_default_distribution() {
    assert_eq!(
        parse_list_verbose(SINGLE).unwrap(),
        vec![dist(
            "Debian",
            DistributionState::Running,
            "Running",
            2,
            true
        )]
    );
}

#[test]
fn parses_several_distributions_with_stopped_and_wsl1() {
    let text = "  NAME              STATE           VERSION\n\
                * Ubuntu-24.04      Stopped         2\n  \
                docker-desktop    Running         2\n  \
                kali-linux        Stopped         1\n  \
                my_distro.v2      Installing      2\n";
    assert_eq!(
        parse_list_verbose(text).unwrap(),
        vec![
            dist(
                "Ubuntu-24.04",
                DistributionState::Stopped,
                "Stopped",
                2,
                true
            ),
            dist(
                "docker-desktop",
                DistributionState::Running,
                "Running",
                2,
                false
            ),
            dist(
                "kali-linux",
                DistributionState::Stopped,
                "Stopped",
                1,
                false
            ),
            dist(
                "my_distro.v2",
                DistributionState::Installing,
                "Installing",
                2,
                false
            ),
        ]
    );
}

#[test]
fn maps_every_english_state_and_keeps_other_words_raw() {
    let text = "NAME STATE        VERSION\n\
                a    Running      2\nb    Stopped      2\nc    Installing   2\nd    Converting   2\ne    Uninstalling 2\n\
                f    Detenido     2\ng    running      1\n";
    let states: Vec<_> = parse_list_verbose(text)
        .unwrap()
        .into_iter()
        .map(|d| (d.state, d.state_raw))
        .collect();
    assert_eq!(
        states,
        vec![
            (DistributionState::Running, "Running".into()),
            (DistributionState::Stopped, "Stopped".into()),
            (DistributionState::Installing, "Installing".into()),
            (DistributionState::Converting, "Converting".into()),
            (DistributionState::Uninstalling, "Uninstalling".into()),
            (
                DistributionState::Other("Detenido".into()),
                "Detenido".into()
            ),
            (DistributionState::Other("running".into()), "running".into()),
        ]
    );
}

#[test]
fn does_not_depend_on_the_header_words() {
    let text = "  NOMBRE      ESTADO          VERSIÓN\r\n* Debian      Running         2\r\n  Ubuntu      Detenido        1\r\n";
    assert_eq!(
        parse_list_verbose(text).unwrap(),
        vec![
            dist("Debian", DistributionState::Running, "Running", 2, true),
            dist(
                "Ubuntu",
                DistributionState::Other("Detenido".into()),
                "Detenido",
                1,
                false
            ),
        ]
    );
}

#[test]
fn keeps_names_with_spaces_and_multi_word_states_whole() {
    let text = "  NOMBRE      ESTADO          VERSIÓN\n* Ubuntu Dev  En ejecución    2\n  Debian      Detenido        1\n  Ubuntu Dev  Running         2\n";
    let got: Vec<_> = parse_list_verbose(text)
        .unwrap()
        .into_iter()
        .map(|d| format!("{}|{}", d.name, d.state_raw))
        .collect();
    assert_eq!(
        got,
        [
            "Ubuntu Dev|En ejecución",
            "Debian|Detenido",
            "Ubuntu Dev|Running"
        ]
    );
}

#[test]
fn tolerates_crlf_bom_and_blank_lines() {
    let text = "\u{feff}\r\n  NAME      STATE           VERSION\r\n\r\n* Debian    Running         2\r\n\r\n   \r\n";
    assert_eq!(
        parse_list_verbose(text).unwrap(),
        vec![dist(
            "Debian",
            DistributionState::Running,
            "Running",
            2,
            true
        )]
    );
}

#[test]
fn decoded_utf16_output_parses_end_to_end() {
    let text = decode_wsl_output(&utf16le(SINGLE, true)).unwrap();
    assert_eq!(parse_list_verbose(&text).unwrap().len(), 1);
}

// Real bytes captured on 2026-12-08 from the user's Windows (Spanish locale, header printed
// in English) with `cmd /c "wsl.exe --list --verbose > %TEMP%\wsl-list.bin"`:
// UTF-16LE without BOM, CRLF line endings, one default Debian distribution on WSL 2.
#[rustfmt::skip]
const REAL_RUNNING: [u8; 136] = [
    0x20, 0x00, 0x20, 0x00, 0x4E, 0x00, 0x41, 0x00, 0x4D, 0x00, 0x45, 0x00, 0x20, 0x00, 0x20, 0x00,
    0x20, 0x00, 0x20, 0x00, 0x20, 0x00, 0x20, 0x00, 0x53, 0x00, 0x54, 0x00, 0x41, 0x00, 0x54, 0x00,
    0x45, 0x00, 0x20, 0x00, 0x20, 0x00, 0x20, 0x00, 0x20, 0x00, 0x20, 0x00, 0x20, 0x00, 0x20, 0x00,
    0x20, 0x00, 0x20, 0x00, 0x20, 0x00, 0x20, 0x00, 0x56, 0x00, 0x45, 0x00, 0x52, 0x00, 0x53, 0x00,
    0x49, 0x00, 0x4F, 0x00, 0x4E, 0x00, 0x0D, 0x00, 0x0A, 0x00, 0x2A, 0x00, 0x20, 0x00, 0x44, 0x00,
    0x65, 0x00, 0x62, 0x00, 0x69, 0x00, 0x61, 0x00, 0x6E, 0x00, 0x20, 0x00, 0x20, 0x00, 0x20, 0x00,
    0x20, 0x00, 0x52, 0x00, 0x75, 0x00, 0x6E, 0x00, 0x6E, 0x00, 0x69, 0x00, 0x6E, 0x00, 0x67, 0x00,
    0x20, 0x00, 0x20, 0x00, 0x20, 0x00, 0x20, 0x00, 0x20, 0x00, 0x20, 0x00, 0x20, 0x00, 0x20, 0x00,
    0x20, 0x00, 0x32, 0x00, 0x0D, 0x00, 0x0A, 0x00,
];

// Same capture with the machine stopped (`Running` replaced by `Stopped`).
#[rustfmt::skip]
const REAL_STOPPED: [u8; 136] = [
    0x20, 0x00, 0x20, 0x00, 0x4E, 0x00, 0x41, 0x00, 0x4D, 0x00, 0x45, 0x00, 0x20, 0x00, 0x20, 0x00,
    0x20, 0x00, 0x20, 0x00, 0x20, 0x00, 0x20, 0x00, 0x53, 0x00, 0x54, 0x00, 0x41, 0x00, 0x54, 0x00,
    0x45, 0x00, 0x20, 0x00, 0x20, 0x00, 0x20, 0x00, 0x20, 0x00, 0x20, 0x00, 0x20, 0x00, 0x20, 0x00,
    0x20, 0x00, 0x20, 0x00, 0x20, 0x00, 0x20, 0x00, 0x56, 0x00, 0x45, 0x00, 0x52, 0x00, 0x53, 0x00,
    0x49, 0x00, 0x4F, 0x00, 0x4E, 0x00, 0x0D, 0x00, 0x0A, 0x00, 0x2A, 0x00, 0x20, 0x00, 0x44, 0x00,
    0x65, 0x00, 0x62, 0x00, 0x69, 0x00, 0x61, 0x00, 0x6E, 0x00, 0x20, 0x00, 0x20, 0x00, 0x20, 0x00,
    0x20, 0x00, 0x53, 0x00, 0x74, 0x00, 0x6F, 0x00, 0x70, 0x00, 0x70, 0x00, 0x65, 0x00, 0x64, 0x00,
    0x20, 0x00, 0x20, 0x00, 0x20, 0x00, 0x20, 0x00, 0x20, 0x00, 0x20, 0x00, 0x20, 0x00, 0x20, 0x00,
    0x20, 0x00, 0x32, 0x00, 0x0D, 0x00, 0x0A, 0x00,
];

#[test]
fn real_windows_capture_running_decodes_and_parses() {
    assert_eq!(REAL_RUNNING.len(), 136);
    let text = decode_wsl_output(&REAL_RUNNING).unwrap();
    assert_eq!(
        text,
        "  NAME      STATE           VERSION\r\n* Debian    Running         2\r\n"
    );
    assert_eq!(
        parse_list_verbose(&text).unwrap(),
        vec![dist(
            "Debian",
            DistributionState::Running,
            "Running",
            2,
            true
        )]
    );
}

#[test]
fn real_windows_capture_stopped_decodes_and_parses() {
    assert_eq!(REAL_STOPPED.len(), 136);
    let text = decode_wsl_output(&REAL_STOPPED).unwrap();
    assert_eq!(
        text,
        "  NAME      STATE           VERSION\r\n* Debian    Stopped         2\r\n"
    );
    assert_eq!(
        parse_list_verbose(&text).unwrap(),
        vec![dist(
            "Debian",
            DistributionState::Stopped,
            "Stopped",
            2,
            true
        )]
    );
}

#[test]
fn output_without_data_rows_is_empty() {
    let english = "Windows Subsystem for Linux has no installed distributions.\r\n\
                   Distributions can be installed by visiting the Microsoft Store:\r\n\
                   https://aka.ms/wslstore\r\n";
    let spanish = "El Subsistema de Windows para Linux no tiene distribuciones instaladas.\r\n\
                   Puede instalar una distribución desde Microsoft Store:\r\n\
                   https://aka.ms/wslstore\r\n";
    for text in [
        "",
        "\r\n\r\n",
        "  NAME      STATE           VERSION\r\n",
        "  NAME      STATE           VERSION\r\n\r\n\r\n",
        english,
        spanish,
    ] {
        assert_eq!(parse_list_verbose(text).unwrap(), Vec::new(), "{text:?}");
    }
}

#[test]
fn rejects_unsupported_versions_for_the_row() {
    for version in ["0", "3", "12"] {
        let text =
            format!("  NAME      STATE           VERSION\n* Debian    Running         {version}\n");
        assert!(
            matches!(
                parse_list_verbose(&text),
                Err(WslParseError::UnsupportedVersion { .. })
            ),
            "{version}"
        );
    }
}

#[test]
fn rejects_malformed_rows() {
    for row in [
        "* Debian    Running",
        "            Running         2",
        "* Debian                    2",
        "* Debian    Running         x",
        "? Debian    Running         2",
    ] {
        let text = format!("  NAME      STATE           VERSION\n{row}\n");
        assert!(parse_list_verbose(&text).is_err(), "{text:?}");
    }
}

#[test]
fn tool_owned_distributions_are_recognised_by_name_ignoring_case() {
    for name in [
        "docker-desktop",
        "docker-desktop-data",
        "Docker-Desktop",
        "rancher-desktop",
        "rancher-desktop-data",
    ] {
        let tool = dist(name, DistributionState::Stopped, "Stopped", 2, false);
        assert!(tool.is_tool_owned(), "{name}");
    }
    for name in [
        "Debian",
        "Ubuntu-24.04",
        "docker-desktop-2",
        "my-docker-desktop",
    ] {
        let user = dist(name, DistributionState::Stopped, "Stopped", 2, false);
        assert!(!user.is_tool_owned(), "{name}");
    }
}

#[test]
fn tool_owned_distributions_name_the_tool_that_owns_them() {
    for (name, owner) in [
        ("docker-desktop", "Docker Desktop"),
        ("Docker-Desktop-Data", "Docker Desktop"),
        ("rancher-desktop", "Rancher Desktop"),
        ("RANCHER-DESKTOP-DATA", "Rancher Desktop"),
    ] {
        assert_eq!(tool_owner(name), Some(owner), "{name}");
        let tool = dist(name, DistributionState::Stopped, "Stopped", 2, false);
        assert_eq!(tool.owner(), Some(owner), "{name}");
    }
    for name in ["Debian", "docker-desktop-2", "my-docker-desktop", ""] {
        assert_eq!(tool_owner(name), None, "{name}");
    }
}

/// Captured on a Spanish-locale Windows, 2026-12-08 (`wsl -d NoExiste --exec true`).
const SPANISH_DISTRO_NOT_FOUND: &str = "No hay ninguna distribución con el nombre proporcionado.\r\nCódigo de error: Wsl/Service/WSL_E_DISTRO_NOT_FOUND";
/// Same machine; the Linux side speaks English.
const MISSING_AGENT: &str = "<3>WSL (23828 - Relay) ERROR: CreateProcessCommon:818: execvpe(/home/user/no-existe) failed: No such file or directory";

#[test]
fn stderr_keeps_the_real_messages_intact_in_every_encoding() {
    for text in [SPANISH_DISTRO_NOT_FOUND, MISSING_AGENT] {
        for bytes in [
            utf16le(text, false),
            utf16le(text, true),
            text.as_bytes().to_vec(),
            [&[0xEF, 0xBB, 0xBF][..], text.as_bytes()].concat(),
        ] {
            assert_eq!(decode_wsl_stderr(&bytes), text);
        }
    }
}

#[test]
fn stderr_tolerates_a_tail_cut_inside_a_utf16_unit() {
    let bytes = utf16le(SPANISH_DISTRO_NOT_FOUND, false);
    assert_eq!(
        decode_wsl_stderr(&bytes[1..]),
        &SPANISH_DISTRO_NOT_FOUND[1..]
    );
    assert_eq!(
        decode_wsl_stderr(&bytes[..bytes.len() - 1]),
        &SPANISH_DISTRO_NOT_FOUND[..SPANISH_DISTRO_NOT_FOUND.len() - 1]
    );
}

#[test]
fn stderr_never_fails_on_invalid_input() {
    assert_eq!(decode_wsl_stderr(b""), "");
    assert_eq!(decode_wsl_stderr(b"a"), "a");
    assert_eq!(decode_wsl_stderr(&[0xFF, 0xFE, 0x00]), "");
    assert_eq!(
        decode_wsl_stderr(b"bad \xFF byte".as_slice()),
        "bad \u{FFFD} byte"
    );
    // A lone surrogate becomes the replacement character.
    assert_eq!(
        decode_wsl_stderr(&[b'a', 0, 0x00, 0xD8, b'b', 0]),
        "a\u{FFFD}b"
    );
}
