//! Random-move scramble generator, identical to `scripts/scramble.py` for
//! every seed: CPython's `random.Random(int)` over MT19937.

const FACES: [&str; 6] = ["U", "D", "L", "R", "F", "B"];
const SUFFIX: [&str; 3] = ["", "'", "2"];

/// The subset of CPython's `random.Random` the scramble uses.
pub struct PyRandom(mt19937::MT19937);

impl PyRandom {
    /// `random.Random(seed)`: `init_by_array` over the 32-bit little-endian
    /// limbs of `abs(seed)`, at least one limb.
    pub fn new(seed: i64) -> PyRandom {
        let mut n = seed.unsigned_abs();
        let mut key = Vec::new();
        loop {
            key.push((n & 0xffff_ffff) as u32);
            n >>= 32;
            if n == 0 {
                break;
            }
        }
        PyRandom(mt19937::MT19937::new_with_slice_seed(&key))
    }

    /// `getrandbits(k)` for `1 <= k <= 32`.
    pub fn getrandbits(&mut self, k: u32) -> u32 {
        use rand_core::Rng;
        self.0.next_u32() >> (32 - k)
    }

    /// `_randbelow_with_getrandbits(n)`.
    pub fn randbelow(&mut self, n: u32) -> u32 {
        let k = 32 - n.leading_zeros();
        let mut r = self.getrandbits(k);
        while r >= n {
            r = self.getrandbits(k);
        }
        r
    }

    /// `choice(seq)`.
    pub fn choice<'a, T>(&mut self, items: &'a [T]) -> &'a T {
        &items[self.randbelow(items.len() as u32) as usize]
    }
}

fn axis(face: &str) -> u8 {
    match face {
        "U" | "D" => 0,
        "L" | "R" => 1,
        _ => 2,
    }
}

/// `scripts/scramble.py::generate(length, seed)`.
pub fn generate(length: u32, seed: i64) -> String {
    let mut rng = PyRandom::new(seed);
    let mut moves: Vec<String> = Vec::new();
    let mut prev_face: Option<&str> = None;
    let mut prev_axis: Option<u8> = None;
    for _ in 0..length {
        let face = loop {
            let face = *rng.choice(&FACES);
            if Some(face) == prev_face {
                continue;
            }
            if moves.len() >= 2
                && Some(axis(face)) == prev_axis
                && Some(axis(&moves[moves.len() - 2][..1])) == prev_axis
            {
                continue;
            }
            break face;
        };
        let suffix = *rng.choice(&SUFFIX);
        moves.push(format!("{face}{suffix}"));
        prev_face = Some(face);
        prev_axis = Some(axis(face));
    }
    moves.join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn getrandbits_matches_cpython() {
        // [random.Random(s).getrandbits(32) for _ in range(3)], CPython 3.14.7
        let cases: [(i64, [u32; 3]); 5] = [
            (42, [2746317213, 478163327, 107420369]),
            (-42, [2746317213, 478163327, 107420369]),
            (0, [3626764237, 1654615998, 3255389356]),
            (1788380253, [1394749194, 698152413, 1627628571]),
            ((1 << 40) + 5, [2166296868, 2220160828, 1153647273]),
        ];
        for (seed, expected) in cases {
            let mut r = PyRandom::new(seed);
            let got = [r.getrandbits(32), r.getrandbits(32), r.getrandbits(32)];
            assert_eq!(got, expected, "seed {seed}");
        }
    }

    #[test]
    fn randbelow_matches_cpython() {
        let mut r = PyRandom::new(42);
        let got: Vec<u32> = (0..10).map(|_| r.randbelow(6)).collect();
        assert_eq!(got, vec![5, 0, 0, 5, 2, 1, 1, 1, 5, 0]);
    }

    #[test]
    fn scrambles_match_scripts_scramble_py() {
        let cases: [(i64, &str); 5] = [
            (42, "B U2 L D B F R U D F2 U2 D2 B2 F' D' F' U B' L' D"),
            (43, "U' B R' B2 U' F' U2 R2 L2 F' R U R U F' D' F2 L2 D' U"),
            (
                0,
                "R' U' F' R' L2 D2 L U2 L2 B2 D' U2 B' R2 U' R' F2 D2 R' F'",
            ),
            (
                1788380253,
                "L R2 D' U L R2 B R' D L B' U D' B2 D2 F' B D R B'",
            ),
            (
                (1 << 40) + 5,
                "F2 L2 U2 D B2 D B' U2 D' R L' D2 U B' U R D2 F R F'",
            ),
        ];
        for (seed, expected) in cases {
            assert_eq!(generate(20, seed), expected, "seed {seed}");
        }
    }
}
