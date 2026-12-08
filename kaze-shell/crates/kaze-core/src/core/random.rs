use std::fs::File;
use std::io::{self, Read};
use std::sync::{Mutex, MutexGuard, OnceLock};

const STATE_SIZE: usize = 624;

pub struct Mt19937 {
    state: [u32; STATE_SIZE],
    index: usize,
}

impl Mt19937 {
    pub fn new(seed: u32) -> Self {
        let mut state = [0; STATE_SIZE];
        state[0] = seed;
        for i in 1..STATE_SIZE {
            let previous = state[i - 1];
            state[i] = 1812433253u32
                .wrapping_mul(previous ^ (previous >> 30))
                .wrapping_add(i as u32);
        }
        Self {
            state,
            index: STATE_SIZE,
        }
    }

    pub fn next_u32(&mut self) -> u32 {
        if self.index == STATE_SIZE {
            for i in 0..STATE_SIZE {
                let combined = (self.state[i] & 0x8000_0000)
                    | (self.state[(i + 1) % STATE_SIZE] & 0x7fff_ffff);
                let twist = if combined & 1 == 0 { 0 } else { 0x9908_b0df };
                self.state[i] = self.state[(i + 397) % STATE_SIZE] ^ (combined >> 1) ^ twist;
            }
            self.index = 0;
        }
        let mut value = self.state[self.index];
        self.index += 1;
        value ^= value >> 11;
        value ^= (value << 7) & 0x9d2c_5680;
        value ^= (value << 15) & 0xefc6_0000;
        value ^ (value >> 18)
    }

    pub fn random_float(&mut self, min: f32, max: f32) -> f32 {
        let sample = (self.next_u32() as f32 / 4294967296.0).min(1.0f32.next_down());
        sample * (max - min) + min
    }
}

pub fn rng() -> io::Result<MutexGuard<'static, Mt19937>> {
    static RNG: OnceLock<Mutex<Mt19937>> = OnceLock::new();
    if RNG.get().is_none() {
        let mut bytes = [0; 4];
        File::open("/dev/urandom")?.read_exact(&mut bytes)?;
        let _ = RNG.set(Mutex::new(Mt19937::new(u32::from_ne_bytes(bytes))));
    }
    Ok(RNG
        .get()
        .expect("initialized random generator")
        .lock()
        .expect("random generator lock"))
}

pub fn random_float(min: f32, max: f32) -> io::Result<f32> {
    Ok(rng()?.random_float(min, max))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn matches_mt19937_reference_and_range() {
        let mut rng = Mt19937::new(5489);
        assert_eq!(rng.next_u32(), 3499211612);
        assert_eq!(rng.next_u32(), 581869302);
        assert_eq!(rng.next_u32(), 3890346734);
        for _ in 0..1000 {
            assert!((-3.0..2.0).contains(&rng.random_float(-3.0, 2.0)));
        }
        assert_eq!(rng.random_float(2.0, 2.0), 2.0);
    }
}
