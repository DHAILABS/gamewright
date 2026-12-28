//! Slice 34 (findings 4b.4 and 4d): a duplicate name made by `.around()`, `.along()` or a row says
//! where it came from and how to name it. Two unnamed boxes copied with `.around()` both become
//! `box_ring` holding `box_1...`; one part laid `.along()` two paths gives two `post_row` groups.

/// The hint added to a duplicate-name error when the name looks made by a copying call.
pub(crate) fn hint(name: &str) -> String {
    let numbered = name
        .rsplit_once('_')
        .is_some_and(|(stem, n)| !stem.is_empty() && !n.is_empty() && n.chars().all(|c| c.is_ascii_digit()));
    let made = numbered || name.ends_with("_ring") || name.ends_with("_row") || name.ends_with("_along");
    if !made {
        return String::new();
    }
    format!(
        " ({name:?} looks made from a part's name by .around(), .along() or another copying call: give each \
         call its own name=, or name the part first, e.g. mw.box(..., name=\"pillar\"))"
    )
}

#[cfg(test)]
mod tests {
    use super::hint;

    #[test]
    fn copies_get_a_hint_and_names_given_by_hand_do_not() {
        assert!(hint("box_1").contains(".around()"));
        assert!(hint("box_ring").contains("name="));
        assert!(hint("post_row").contains(".along()"));
        assert_eq!(hint("door"), "");
    }
}
