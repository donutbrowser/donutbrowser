//! The same numbers on every machine for the same start.

pub struct Random(u64);

impl Random {
  pub fn new(seed: u64) -> Self {
    Self(seed)
  }

  fn next(&mut self) -> u64 {
    self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
    let mut value = self.0;
    value = (value ^ (value >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    value = (value ^ (value >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    value ^ (value >> 31)
  }

  pub fn unit(&mut self) -> f32 {
    (self.next() >> 40) as f32 / (1u64 << 24) as f32
  }

  pub fn below(&mut self, limit: usize) -> usize {
    (self.next() % limit.max(1) as u64) as usize
  }

  pub fn chance(&mut self, share: f32) -> bool {
    self.unit() < share
  }

  pub fn pick<'a, T>(&mut self, list: &'a [T]) -> &'a T {
    &list[self.below(list.len())]
  }

  pub fn shuffle<T>(&mut self, list: &mut [T]) {
    for i in (1..list.len()).rev() {
      list.swap(i, self.below(i + 1));
    }
  }
}
