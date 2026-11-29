use super::*;

#[test]
fn accepts_relative_paths_of_allowed_segments() {
    for path in [
        "bundle.js",
        "assets/logo.png",
        "assets/a/b/C-d_e.9",
        "...a",
        "a..b",
        "assets/logo@2x.png",
        "assets/c++.png",
    ] {
        assert_eq!(validate_relative_path(path), Ok(()), "{path}");
    }
}

#[test]
fn rejects_each_rule() {
    let cases = [
        ("", PathError::Empty),
        ("/assets/a.png", PathError::Absolute),
        ("/", PathError::Absolute),
        ("assets\\a.png", PathError::Backslash),
        ("assets//a.png", PathError::EmptySegment),
        ("assets/", PathError::EmptySegment),
        ("./bundle.js", PathError::DotSegment),
        ("assets/./a.png", PathError::DotSegment),
        ("assets/../bundle.js", PathError::DotSegment),
        ("../bundle.js", PathError::DotSegment),
        ("..", PathError::DotSegment),
        ("assets/a b.png", PathError::InvalidCharacter),
        ("C:/bundle.js", PathError::InvalidCharacter),
        ("assets/caf\u{e9}.png", PathError::InvalidCharacter),
        ("assets/a\0.png", PathError::InvalidCharacter),
        ("assets/a%2e.png", PathError::InvalidCharacter),
        ("assets/a:b.png", PathError::InvalidCharacter),
    ];
    for (path, error) in cases {
        assert_eq!(validate_relative_path(path), Err(error), "{path:?}");
        assert_eq!(PackagePath::parse(path.to_owned()), Err(error), "{path:?}");
    }
}

#[test]
fn package_path_keeps_its_text_segments_and_case_fold() {
    let path = PackagePath::parse("Assets/Icons/X.PNG".to_owned()).unwrap();
    assert_eq!(path.as_str(), "Assets/Icons/X.PNG");
    assert_eq!(
        path.segments().collect::<Vec<_>>(),
        ["Assets", "Icons", "X.PNG"]
    );
    assert_eq!(path.folded(), "assets/icons/x.png");
}
