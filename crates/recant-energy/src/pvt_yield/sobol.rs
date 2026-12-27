/// Joe and Kuo, new-joe-kuo-6.21201, rows 2 through 12.
/// Each row stores the middle polynomial coefficients and the odd
/// starting numerators. Their count is the polynomial degree.
const SEEDS: [(u32, &[u32]); 11] = [
    (0, &[1]),
    (1, &[1, 3]),
    (1, &[1, 3, 1]),
    (2, &[1, 1, 1]),
    (1, &[1, 1, 3, 3]),
    (4, &[1, 3, 5, 13]),
    (2, &[1, 1, 5, 5, 17]),
    (4, &[1, 1, 5, 5, 5]),
    (7, &[1, 1, 7, 11, 19]),
    (11, &[1, 1, 5, 1, 1]),
    (13, &[1, 1, 1, 3, 11]),
];

fn directions(column: usize) -> [u32; 32] {
    if column == 0 {
        return std::array::from_fn(|i| 1 << (31 - i));
    }
    let (coeff, seeds) = SEEDS[column - 1];
    let degree = seeds.len();
    let mut v = [0; 32];
    for (i, seed) in seeds.iter().enumerate() {
        v[i] = seed << (31 - i);
    }
    for i in degree..32 {
        let prev = v[i - degree];
        v[i] = prev ^ (prev >> degree);
        for k in 1..degree {
            if coeff & (1 << (degree - 1 - k)) != 0 {
                v[i] ^= v[i - k];
            }
        }
    }
    v
}

/// Deterministic 32-bit Gray-code Sobol points in [0, 1), including the
/// origin. Use a power-of-two prefix for exact one-dimensional balance.
#[derive(Clone, Debug)]
pub struct Sobol<const D: usize> {
    directions: [[u32; 32]; D],
    state: [u32; D],
    index: Option<u32>,
}

impl<const D: usize> Sobol<D> {
    /// Start a sequence of one to eight dimensions.
    pub fn new() -> Result<Self, String> {
        if !(1..=8).contains(&D) {
            return Err("Sobol dimension must be in 1..=8".into());
        }
        Ok(Self::columns(0))
    }

    fn columns(offset: usize) -> Self {
        Self {
            directions: std::array::from_fn(|i| directions(i + offset)),
            state: [0; D],
            index: Some(0),
        }
    }
}

impl Sobol<6> {
    pub(crate) fn spatial_pairs() -> impl Iterator<Item = ([f64; 6], [f64; 6])> {
        Self::columns(0).zip(Self::columns(6))
    }
}

impl<const D: usize> Iterator for Sobol<D> {
    type Item = [f64; D];

    fn next(&mut self) -> Option<Self::Item> {
        let index = self.index?;
        if index != 0 {
            let bit = index.trailing_zeros() as usize;
            for (word, v) in self.state.iter_mut().zip(&self.directions) {
                *word ^= v[bit];
            }
        }
        self.index = index.checked_add(1);
        Some(self.state.map(|x| f64::from(x) / 4_294_967_296.0))
    }
}

/// Use disjoint columns of one digital net for A and B. Reusing a shifted
/// copy of the A columns would correlate each factor with its replacement.
pub(super) fn pairs() -> impl Iterator<Item = ([f64; 5], [f64; 5])> {
    Sobol::<5>::columns(0).zip(Sobol::<5>::columns(5))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn joe_kuo_gray_code_and_paired_columns() {
        assert!(Sobol::<0>::new().is_err());
        assert!(Sobol::<9>::new().is_err());
        let mut points = Sobol::<8>::new().unwrap();
        assert_eq!(points.next(), Some([0.0; 8]));
        assert_eq!(points.next(), Some([0.5; 8]));
        assert_eq!(
            points.next(),
            Some([0.75, 0.25, 0.25, 0.25, 0.75, 0.75, 0.25, 0.75])
        );
        let (a, b) = pairs().nth(63).unwrap();
        assert_eq!(a, [1., 51., 23., 29., 55.].map(|v| v / 64.0));
        assert_eq!(b, [9., 37., 9., 53., 37.].map(|v| v / 64.0));
        let (a, b) = pairs().nth(32767).unwrap();
        assert_eq!(a, [1., 21845., 12407., 16641., 16561.].map(|v| v / 32768.0));
        assert_eq!(
            b,
            [23403., 15395., 32593., 24853., 10691.].map(|v| v / 32768.0)
        );
    }

    #[test]
    fn dyadic_prefixes_stratify_axes_and_balance_orthants() {
        for n in [256, 1024, 4096] {
            let mut bins = vec![[0; 8]; n];
            let mut orthants = [0; 256];
            for point in Sobol::<8>::new().unwrap().take(n) {
                let mut mask = 0;
                for (i, x) in point.into_iter().enumerate() {
                    assert!((0.0..1.0).contains(&x));
                    bins[(x * n as f64) as usize][i] += 1;
                    mask |= usize::from(x >= 0.5) << i;
                }
                orthants[mask] += 1;
            }
            assert!(bins.iter().all(|b| *b == [1; 8]));
            assert_eq!(orthants, [n / 256; 256]);
        }
    }
}
