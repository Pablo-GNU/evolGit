use evolgit_git::path::GitPath;
use std::path::Path;

#[test]
fn path_construction_preserves_bytes() {
    assert_eq!(GitPath::from("a b").as_bytes(), b"a b");
    assert_eq!(GitPath::from(vec![0xff]).as_bytes(), &[0xff]);
}

#[test]
fn text_path_converts_to_native_path() {
    assert_eq!(
        GitPath::from("a b").to_path_buf().unwrap(),
        Path::new("a b")
    );
}

#[test]
fn lossy_path_display() {
    let bytes = GitPath::from(b"a \xff".to_vec());
    assert_eq!(bytes.to_string_lossy(), "a \u{fffd}");
    assert_eq!(bytes.to_string(), "a \u{fffd}");
}

#[cfg(unix)]
#[test]
fn unix_path_round_trips_bytes() {
    use std::os::unix::ffi::OsStrExt;

    let bytes = b"a b\n\xff\xfe";
    let path = GitPath::from(bytes.to_vec());
    assert_eq!(path.to_path_buf().unwrap().as_os_str().as_bytes(), bytes);
}

#[cfg(windows)]
#[test]
fn windows_requires_utf8() {
    assert!(GitPath::from(vec![0xff]).to_path_buf().is_err());
}
