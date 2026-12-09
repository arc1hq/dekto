use super::*;

fn paths(count: usize) -> Vec<PathBuf> {
    (0..count)
        .map(|index| format!("/private/{index}.png").into())
        .collect()
}

#[test]
fn a_spent_handle_space_admits_nothing_and_never_wraps() {
    let mut grants = Grants {
        next: FileHandle::new(u32::MAX),
        ..Grants::default()
    };
    let last = grants.admit_drop(&paths(2), false).unwrap();
    assert_eq!(last.len(), 1);
    assert_eq!(last[0].handle.get(), u32::MAX);
    assert!(grants.is_exhausted());
    assert_eq!(grants.admit_drop(&paths(1), false), None);
    let picked = PickedEntry {
        path: "/private/a.txt".into(),
        kind: EntryKind::File,
    };
    assert!(grants.admit_open(&[picked], true, false).is_empty());
    assert_eq!(grants.admit_save(Path::new("/private/b.txt"), false), None);
    assert_eq!(grants.len(), 1);
    assert_eq!(grants.groups.len(), 1);
}

#[test]
fn rights_bits_are_distinct_and_entries_take_their_kind() {
    let all = [Right::Read, Right::Write, Right::List];
    for right in all {
        let only = Rights::NONE.with(right);
        for other in all {
            assert_eq!(only.allows(other), right == other);
        }
    }
    assert_eq!(
        Rights::entry(EntryKind::File, false),
        Rights::NONE.with(Right::Read)
    );
    assert_eq!(
        Rights::entry(EntryKind::Directory, true),
        Rights::NONE.with(Right::List).with(Right::Write)
    );
}
