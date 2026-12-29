use std::ops::Range;

const HISTORY_BYTES: usize = 256 * 1024 * 1024;

/// Keep the newest undo step even if it alone exceeds the budget.
pub fn history_limit(sizes_newest_first: impl Iterator<Item = usize>) -> usize {
    let mut remaining = HISTORY_BYTES;
    let mut keep = 0;
    for size in sizes_newest_first.take(20) {
        if keep > 0 && size > remaining {
            break;
        }
        remaining = remaining.saturating_sub(size);
        keep += 1;
    }
    keep
}

pub fn thumbnail_range(first: usize, count: usize, len: usize) -> Range<usize> {
    if count == 0 || first >= len {
        return 0..0;
    }
    first.saturating_sub(8)..(first + count + 8).min(len)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn history_respects_bytes_and_step_count() {
        assert_eq!(history_limit(std::iter::repeat(6000 * 4000 * 4)), 2);
        assert_eq!(history_limit(std::iter::repeat(4)), 20);
        assert_eq!(history_limit([HISTORY_BYTES + 1, 4].into_iter()), 1);
        assert_eq!(history_limit([4, HISTORY_BYTES - 4, 4].into_iter()), 2);
    }

    #[test]
    fn thumbnails_in_large_folder() {
        assert_eq!(thumbnail_range(0, 10, 10_000), 0..18);
        assert_eq!(thumbnail_range(5000, 10, 10_000), 4992..5018);
        assert_eq!(thumbnail_range(9999, 10, 10_000), 9991..10_000);
        assert_eq!(thumbnail_range(0, 0, 10_000), 0..0);
        assert_eq!(thumbnail_range(0, 10, 0), 0..0);
    }
}
