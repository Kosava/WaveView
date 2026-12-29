//! 8-bit luma, red, green, blue and alpha. RGB and luma ignore invisible pixels.
pub type Histogram = [[u64; 256]; 5];

pub fn count(pixels: &[u8]) -> Box<Histogram> {
    let mut bins = Box::new([[0; 256]; 5]);
    for p in pixels.chunks_exact(4) {
        bins[4][p[3] as usize] += 1;
        if p[3] == 0 {
            continue;
        }
        let y = (2126 * p[0] as usize + 7152 * p[1] as usize + 722 * p[2] as usize + 5000) / 10000;
        bins[0][y] += 1;
        for i in 0..3 {
            bins[i + 1][p[i] as usize] += 1;
        }
    }
    bins
}

pub fn heights(bins: &[u64; 256]) -> Vec<i32> {
    let peak = bins.iter().copied().max().unwrap_or(0).max(1);
    bins.iter().map(|&n| (n * 96).div_ceil(peak) as i32).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn colors_and_transparency() {
        let h = count(&[255, 0, 0, 255, 0, 255, 0, 128, 0, 0, 255, 0]);
        assert_eq!((h[0][54], h[0][182]), (1, 1));
        assert_eq!((h[1][255], h[2][255], h[3][255]), (1, 1, 0));
        assert_eq!(h[0].iter().sum::<u64>(), 2);
        assert_eq!((h[4][0], h[4][128], h[4][255]), (1, 1, 1));
    }

    #[test]
    fn contrast_and_empty_bins() {
        assert_eq!(heights(&[0; 256]), vec![0; 256]);
        let mut bins = [0; 256];
        bins[0] = 1000;
        bins[1] = 1;
        bins[255] = 500;
        let bars = heights(&bins);
        assert_eq!((bars[0], bars[1], bars[255]), (96, 1, 48));
    }
}
