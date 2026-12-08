use std::sync::{Mutex, MutexGuard, RwLock, RwLockReadGuard, RwLockWriteGuard};

pub trait LockRecover<T> {
    fn lock_recover(&self) -> MutexGuard<'_, T>;
}

impl<T> LockRecover<T> for Mutex<T> {
    fn lock_recover(&self) -> MutexGuard<'_, T> {
        #[allow(clippy::disallowed_methods)] // the one place the plain call belongs
        self.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
    }
}

pub trait RwLockRecover<T> {
    fn read_recover(&self) -> RwLockReadGuard<'_, T>;
    fn write_recover(&self) -> RwLockWriteGuard<'_, T>;
}

impl<T> RwLockRecover<T> for RwLock<T> {
    fn read_recover(&self) -> RwLockReadGuard<'_, T> {
        #[allow(clippy::disallowed_methods)]
        self.read().unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    fn write_recover(&self) -> RwLockWriteGuard<'_, T> {
        #[allow(clippy::disallowed_methods)]
        self.write()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;

    #[test]
    fn a_poisoned_mutex_is_still_usable() {
        let shared = Arc::new(Mutex::new(vec![1, 2, 3]));
        let poisoner = Arc::clone(&shared);
        let panicked = std::thread::spawn(move || {
            let mut guard = poisoner.lock_recover();
            guard.push(4);
            panic!("a request handler died holding the lock");
        })
        .join();
        assert!(panicked.is_err(), "the thread must have panicked");

        assert_eq!(*shared.lock_recover(), vec![1, 2, 3, 4]);
        shared.lock_recover().push(5);
        assert_eq!(shared.lock_recover().len(), 5);
    }

    #[test]
    fn a_poisoned_rwlock_is_still_usable() {
        let shared = Arc::new(RwLock::new(0_u32));
        let poisoner = Arc::clone(&shared);
        let _ = std::thread::spawn(move || {
            let mut guard = poisoner.write_recover();
            *guard = 7;
            panic!("died holding the write lock");
        })
        .join();

        assert_eq!(*shared.read_recover(), 7);
        *shared.write_recover() += 1;
        assert_eq!(*shared.read_recover(), 8);
    }
}
