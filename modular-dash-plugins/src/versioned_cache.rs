//! A single-slot cache keyed by a version number. Callers pass the current version (a row
//! counter, a max id, or a coarse clock tick); the value is rebuilt only when it changes, and
//! concurrent callers wait for one rebuild instead of each doing their own.

use std::future::Future;
use std::sync::Arc;

use tokio::sync::Mutex;

pub struct VersionedCache<T> {
    slot: Mutex<Option<(i64, Arc<T>)>>,
}

impl<T> Default for VersionedCache<T> {
    fn default() -> Self {
        Self::new()
    }
}

impl<T> VersionedCache<T> {
    pub const fn new() -> Self {
        Self {
            slot: Mutex::const_new(None),
        }
    }

    pub async fn get_or_rebuild<F, Fut>(&self, version: i64, rebuild: F) -> Arc<T>
    where
        F: FnOnce() -> Fut,
        Fut: Future<Output = T>,
    {
        let mut slot = self.slot.lock().await;
        if let Some((cached_version, value)) = slot.as_ref() {
            if *cached_version == version {
                return value.clone();
            }
        }
        let value = Arc::new(rebuild().await);
        *slot = Some((version, value.clone()));
        value
    }

    /// Like `get_or_rebuild`, but a failed rebuild is returned and not stored, so one bad
    /// read cannot pin an empty or wrong value until the version next changes.
    pub async fn get_or_try_rebuild<F, Fut, E>(&self, version: i64, rebuild: F) -> Result<Arc<T>, E>
    where
        F: FnOnce() -> Fut,
        Fut: Future<Output = Result<T, E>>,
    {
        let mut slot = self.slot.lock().await;
        if let Some((cached_version, value)) = slot.as_ref() {
            if *cached_version == version {
                return Ok(value.clone());
            }
        }
        let value = Arc::new(rebuild().await?);
        *slot = Some((version, value.clone()));
        Ok(value)
    }

    pub async fn invalidate(&self) {
        *self.slot.lock().await = None;
    }
}

/// A version that changes every `seconds`, for values that may simply go stale.
pub fn clock_version(seconds: u64) -> i64 {
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    (now / seconds.max(1)) as i64
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    #[tokio::test]
    async fn rebuilds_only_when_the_version_changes() {
        let cache: VersionedCache<String> = VersionedCache::new();
        let builds = AtomicUsize::new(0);
        let build = || async {
            builds.fetch_add(1, Ordering::SeqCst);
            "value".to_string()
        };
        assert_eq!(*cache.get_or_rebuild(1, build).await, "value");
        assert_eq!(*cache.get_or_rebuild(1, build).await, "value");
        assert_eq!(builds.load(Ordering::SeqCst), 1);
        cache.get_or_rebuild(2, build).await;
        assert_eq!(builds.load(Ordering::SeqCst), 2);
        cache.invalidate().await;
        cache.get_or_rebuild(2, build).await;
        assert_eq!(builds.load(Ordering::SeqCst), 3);
    }

    #[tokio::test]
    async fn failed_rebuilds_are_not_cached() {
        let cache: VersionedCache<u32> = VersionedCache::new();
        let error: Result<Arc<u32>, &str> = cache.get_or_try_rebuild(1, || async { Err("db down") }).await;
        assert_eq!(error.unwrap_err(), "db down");
        let value = cache.get_or_try_rebuild(1, || async { Ok::<_, &str>(5) }).await.unwrap();
        assert_eq!(*value, 5);
        let again = cache.get_or_try_rebuild(1, || async { Err("not called") }).await.unwrap();
        assert_eq!(*again, 5);
    }

    #[tokio::test]
    async fn concurrent_callers_share_one_rebuild() {
        static CACHE: VersionedCache<u64> = VersionedCache::new();
        static BUILDS: AtomicUsize = AtomicUsize::new(0);
        let tasks: Vec<_> = (0..16)
            .map(|_| {
                tokio::spawn(async {
                    CACHE
                        .get_or_rebuild(7, || async {
                            BUILDS.fetch_add(1, Ordering::SeqCst);
                            tokio::time::sleep(std::time::Duration::from_millis(20)).await;
                            42
                        })
                        .await
                })
            })
            .collect();
        for task in tasks {
            assert_eq!(*task.await.unwrap(), 42);
        }
        assert_eq!(BUILDS.load(Ordering::SeqCst), 1);
    }

    #[test]
    fn clock_versions_tick_at_the_requested_interval() {
        let a = clock_version(60);
        assert!(a > 0);
        assert_eq!(clock_version(60), a);
        assert!(clock_version(1) >= a * 60);
    }
}
