//! Keyboard focus follows visible controls in draw order, wrapping at both ends.

/// Return the neighbor of the first match. A missing focus enters from the chosen end.
pub(crate) fn next<'a, T: PartialEq>(
    mut stops: impl DoubleEndedIterator<Item = &'a T>,
    current: Option<&T>,
    backwards: bool,
) -> Option<&'a T> {
    let mut first = None;
    let mut previous = None;
    while let Some(stop) = stops.next() {
        first.get_or_insert(stop);
        if current == Some(stop) {
            return if backwards {
                previous.or_else(|| stops.next_back()).or(first)
            } else {
                stops.next().or(first)
            };
        }
        previous = Some(stop);
    }
    if backwards {
        previous
    } else {
        first
    }
}
