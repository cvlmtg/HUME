use super::*;

const FILES: usize = 1000;

fn holds(set: &OpenFiles, key: FileId) -> bool {
    set.search(key).any(|visited| visited == key)
}

/// The number of keys of `tree` and its height, once its keys are checked
/// to lie strictly between `low` and `high` in order, and each node's
/// height to be right and its subtrees' heights to differ by at most one.
fn checked(tree: &Tree, low: Option<FileId>, high: Option<FileId>) -> (usize, u8) {
    let Some(node) = tree else {
        return (0, 0);
    };
    assert!(low.is_none_or(|low| low < node.key));
    assert!(high.is_none_or(|high| node.key < high));
    let (left_keys, left_height) = checked(&node.left, low, Some(node.key));
    let (right_keys, right_height) = checked(&node.right, Some(node.key), high);
    assert_eq!(node.height, 1 + left_height.max(right_height));
    assert!(left_height.abs_diff(right_height) <= 1);
    (left_keys + right_keys + 1, node.height)
}

#[test]
fn every_version_holds_its_own_files_and_stays_balanced() {
    let ascending: Vec<usize> = (0..FILES).collect();
    let descending: Vec<usize> = (0..FILES).rev().collect();
    // 7919 is prime and not a factor of 1000, so this visits every index.
    let scrambled: Vec<usize> = (0..FILES).map(|index| index * 7919 % FILES).collect();
    for order in [ascending, descending, scrambled] {
        let mut versions = vec![OpenFiles::default()];
        for &index in &order {
            let next = versions[versions.len() - 1].insert(FileId::new(index));
            versions.push(next);
        }
        for (added, version) in versions.iter().enumerate() {
            let (keys, height) = checked(&version.0, None, None);
            assert_eq!(keys, added);
            let bound = 1.4405 * ((added + 2) as f64).log2();
            assert!(
                f64::from(height) <= bound,
                "{height} high for {added} files"
            );
            for (position, &index) in order.iter().enumerate() {
                assert_eq!(holds(version, FileId::new(index)), position < added);
            }
            assert!(!holds(version, FileId::new(FILES)));
        }
    }
}

#[test]
fn adding_a_held_file_keeps_the_set() {
    let set = OpenFiles::default()
        .insert(FileId::new(2))
        .insert(FileId::new(1));
    let again = set.insert(FileId::new(2));
    assert_eq!(checked(&again.0, None, None), (2, 2));
    assert!(holds(&again, FileId::new(1)) && holds(&again, FileId::new(2)));
}
