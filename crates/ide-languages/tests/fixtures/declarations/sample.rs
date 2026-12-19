//! Shop.
pub mod orders {
    pub struct Order {
        pub id: u64,
        total: i64,
    }

    pub(crate) enum State {
        Open,
        Closed(u8),
    }

    impl Order {
        pub fn new(id: u64) -> Self {
            Self { id, total: 0 }
        }
        fn add(&mut self, amount: i64) {
            self.total += amount;
        }
    }

    impl<T> From<T> for Box<Order> {
        fn from(_: T) -> Self { todo!() }
    }
}

pub trait Priced {
    fn price(&self) -> i64;
}

pub const LIMIT: usize = 10;
static mut COUNT: u32 = 0;
type Id = u64;

macro_rules! log {
    () => {};
}

fn main() {
    let ünïcode = 1;
    fn inner() {}
}
