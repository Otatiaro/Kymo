use super::lines::middle_cut_counts;

/// A name too long keeps the most characters that fit, a third at its
/// start and the rest at its end; one that fits nothing keeps none.
#[test]
fn a_name_cut_in_the_middle_keeps_its_end() {
    // Each character a unit wide, the ellipsis too, in 10 units.
    let fits = |head: usize, tail: usize| head + 1 + tail <= 10;
    assert_eq!(middle_cut_counts(30, fits), (3, 6));
    assert_eq!(middle_cut_counts(30, |_, _| false), (0, 0));
    assert_eq!(middle_cut_counts(11, fits), (3, 6));
}
