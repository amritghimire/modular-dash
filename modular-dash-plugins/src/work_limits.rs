use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

use tokio::sync::{OwnedSemaphorePermit, Semaphore};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum WorkKind {
    Research,
    Situation,
    Assistant,
    MihLookup,
    MihRefresh,
    BillPdf,
    Captions,
    SessionAnalysis,
    ParliamentAnalysis,
    ManualRefresh,
    NewsSourceRefresh,
    Routine,
    DailyBrief,
    RatesRefresh,
    FundamentalsWarm,
    ParliamentRefresh,
    IrdRefresh,
    AlertsRefresh,
    NewsScrape,
    NewsTranslation,
    NewsEmbedding,
    EmbeddingTrim,
    ArchiveMaintenance,
    FeedFetch,
}

impl WorkKind {
    pub const ALL: &[Self] = &[
        Self::Research,
        Self::Situation,
        Self::Assistant,
        Self::MihLookup,
        Self::MihRefresh,
        Self::BillPdf,
        Self::Captions,
        Self::SessionAnalysis,
        Self::ParliamentAnalysis,
        Self::ManualRefresh,
        Self::NewsSourceRefresh,
        Self::Routine,
        Self::DailyBrief,
        Self::RatesRefresh,
        Self::FundamentalsWarm,
        Self::ParliamentRefresh,
        Self::IrdRefresh,
        Self::AlertsRefresh,
        Self::NewsScrape,
        Self::NewsTranslation,
        Self::NewsEmbedding,
        Self::EmbeddingTrim,
        Self::ArchiveMaintenance,
        Self::FeedFetch,
    ];

    fn dedicated(self) -> Option<Dedicated> {
        match self {
            Self::MihLookup | Self::MihRefresh => Some(Dedicated::Mih),
            Self::Research
            | Self::Situation
            | Self::Assistant
            | Self::BillPdf
            | Self::SessionAnalysis
            | Self::ParliamentAnalysis
            | Self::Routine
            | Self::DailyBrief
            | Self::NewsTranslation => Some(Dedicated::Model),
            Self::NewsEmbedding => Some(Dedicated::Embedding),
            Self::FeedFetch => Some(Dedicated::Feed),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Dedicated {
    Mih,
    Model,
    /// Embedding calls are short and must not wait behind an hour-long generation job.
    Embedding,
    Feed,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct LimitConfig {
    pub costly: usize,
    pub mih: usize,
    pub model: usize,
    pub feed_fetch: usize,
}

impl Default for LimitConfig {
    fn default() -> Self {
        Self {
            costly: 4,
            mih: 1,
            model: 2,
            feed_fetch: 4,
        }
    }
}

impl LimitConfig {
    pub fn from_env() -> Result<Self, String> {
        let defaults = Self::default();
        let config = Self {
            costly: env_limit("COSTLY_WORK_LIMIT", defaults.costly)?,
            mih: env_limit("MIH_WORK_LIMIT", defaults.mih)?,
            model: env_limit("MODEL_WORK_LIMIT", defaults.model)?,
            feed_fetch: env_limit("FEED_FETCH_LIMIT", defaults.feed_fetch)?,
        };
        config.validate()?;
        Ok(config)
    }

    fn validate(self) -> Result<(), String> {
        for (name, value, maximum) in [
            ("COSTLY_WORK_LIMIT", self.costly, 64),
            ("MIH_WORK_LIMIT", self.mih, 16),
            ("MODEL_WORK_LIMIT", self.model, 16),
            ("FEED_FETCH_LIMIT", self.feed_fetch, 32),
        ] {
            if value == 0 || value > maximum {
                return Err(format!("{name} must be between 1 and {maximum}"));
            }
        }
        if self.mih > self.costly || self.model > self.costly {
            return Err(
                "MIH_WORK_LIMIT and MODEL_WORK_LIMIT cannot exceed COSTLY_WORK_LIMIT".into(),
            );
        }
        Ok(())
    }
}

fn env_limit(name: &str, default: usize) -> Result<usize, String> {
    match std::env::var(name) {
        Ok(value) => value
            .parse()
            .map_err(|_| format!("{name} must be an integer")),
        Err(std::env::VarError::NotPresent) => Ok(default),
        Err(error) => Err(format!("{name}: {error}")),
    }
}

#[derive(Clone)]
pub struct WorkLimits(Arc<Inner>);

struct Inner {
    config: LimitConfig,
    costly: Arc<Semaphore>,
    mih: Arc<Semaphore>,
    model: Arc<Semaphore>,
    embedding: Arc<Semaphore>,
    feed: Arc<Semaphore>,
    active: AtomicUsize,
    rejected: AtomicUsize,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Busy {
    Costly,
    Mih,
    Model,
    Embedding,
    FeedFetch,
}

const EMBEDDING_SLOTS: usize = 1;

#[derive(Clone, Copy, Debug, Eq, PartialEq, serde::Serialize)]
pub struct PoolUsage {
    pub name: &'static str,
    pub free: usize,
    pub total: usize,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct WorkCounts {
    pub active: usize,
    pub rejected: usize,
}

pub struct WorkPermit {
    limits: WorkLimits,
    _costly: Option<OwnedSemaphorePermit>,
    _dedicated: Option<OwnedSemaphorePermit>,
    mih: Option<MihPermit>,
}

/// Proof that this task holds a slot in the shared MIH semaphore.
pub struct MihPermit(());

impl WorkPermit {
    pub fn mih(&self) -> Option<&MihPermit> {
        self.mih.as_ref()
    }
}

impl Drop for WorkPermit {
    fn drop(&mut self) {
        self.limits.0.active.fetch_sub(1, Ordering::Relaxed);
    }
}

impl WorkLimits {
    pub fn new(config: LimitConfig) -> Result<Self, String> {
        config.validate()?;
        Ok(Self(Arc::new(Inner {
            config,
            costly: Arc::new(Semaphore::new(config.costly)),
            mih: Arc::new(Semaphore::new(config.mih)),
            model: Arc::new(Semaphore::new(config.model)),
            embedding: Arc::new(Semaphore::new(EMBEDDING_SLOTS)),
            feed: Arc::new(Semaphore::new(config.feed_fetch)),
            active: AtomicUsize::new(0),
            rejected: AtomicUsize::new(0),
        })))
    }

    pub fn try_acquire(&self, kind: WorkKind) -> Result<WorkPermit, Busy> {
        let costly = if matches!(kind, WorkKind::FeedFetch | WorkKind::NewsEmbedding) {
            None
        } else {
            Some(self.0.costly.clone().try_acquire_owned().map_err(|_| {
                self.0.rejected.fetch_add(1, Ordering::Relaxed);
                Busy::Costly
            })?)
        };
        let dedicated = match kind.dedicated() {
            Some(group) => {
                let (semaphore, reason) = match group {
                    Dedicated::Mih => (&self.0.mih, Busy::Mih),
                    Dedicated::Model => (&self.0.model, Busy::Model),
                    Dedicated::Embedding => (&self.0.embedding, Busy::Embedding),
                    Dedicated::Feed => (&self.0.feed, Busy::FeedFetch),
                };
                Some(semaphore.clone().try_acquire_owned().map_err(|_| {
                    self.0.rejected.fetch_add(1, Ordering::Relaxed);
                    reason
                })?)
            }
            None => None,
        };
        self.0.active.fetch_add(1, Ordering::Relaxed);
        Ok(WorkPermit {
            limits: self.clone(),
            _costly: costly,
            _dedicated: dedicated,
            mih: matches!(kind, WorkKind::MihLookup | WorkKind::MihRefresh).then_some(MihPermit(())),
        })
    }

    pub fn counts(&self) -> WorkCounts {
        WorkCounts {
            active: self.0.active.load(Ordering::Relaxed),
            rejected: self.0.rejected.load(Ordering::Relaxed),
        }
    }

    /// Free and total slots per pool, for the admin diagnostics page.
    pub fn pools(&self) -> Vec<PoolUsage> {
        let inner = &self.0;
        [
            ("costly", &inner.costly, inner.config.costly),
            ("model", &inner.model, inner.config.model),
            ("embedding", &inner.embedding, EMBEDDING_SLOTS),
            ("mih", &inner.mih, inner.config.mih),
            ("feed", &inner.feed, inner.config.feed_fetch),
        ]
        .into_iter()
        .map(|(name, semaphore, total)| PoolUsage { name, free: semaphore.available_permits(), total })
        .collect()
    }

    pub fn available_feed_slots(&self) -> usize {
        self.0.feed.available_permits()
    }

    /// Wait for a feed-download slot. Feed fetches run inside an already bounded scrape loop,
    /// so waiting is right: a feed that loses the race must still be fetched this cycle.
    pub async fn acquire_feed(&self) -> WorkPermit {
        let permit = self
            .0
            .feed
            .clone()
            .acquire_owned()
            .await
            .expect("feed semaphore is never closed");
        self.0.active.fetch_add(1, Ordering::Relaxed);
        WorkPermit {
            limits: self.clone(),
            _costly: None,
            _dedicated: Some(permit),
            mih: None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn feed_acquire_waits_for_a_free_slot() {
        let limits = WorkLimits::new(LimitConfig {
            costly: 1,
            mih: 1,
            model: 1,
            feed_fetch: 1,
        })
        .unwrap();
        let held = limits.try_acquire(WorkKind::FeedFetch).unwrap();
        let waiting = tokio::spawn({
            let limits = limits.clone();
            async move { limits.acquire_feed().await }
        });
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
        assert!(!waiting.is_finished(), "a held slot must make the fetch wait, not fail");
        drop(held);
        let permit = tokio::time::timeout(std::time::Duration::from_secs(2), waiting)
            .await
            .expect("released slot was not handed over")
            .unwrap();
        assert_eq!(limits.counts().active, 1);
        assert_eq!(limits.counts().rejected, 0);
        drop(permit);
        assert_eq!(limits.counts().active, 0);
    }

    #[test]
    fn every_entry_point_is_bounded_and_releases_its_permit() {
        let limits = WorkLimits::new(LimitConfig::default()).unwrap();
        for &kind in WorkKind::ALL {
            let mut held = Vec::new();
            while let Ok(permit) = limits.try_acquire(kind) {
                held.push(permit);
            }
            assert!(!held.is_empty(), "{kind:?} has no capacity");
            assert!(limits.counts().rejected > 0, "{kind:?} did not reject");
            drop(held);
            assert_eq!(limits.counts().active, 0, "{kind:?} leaked a permit");
        }
    }

    #[test]
    fn clones_share_global_and_dedicated_capacity() {
        let limits = WorkLimits::new(LimitConfig {
            costly: 2,
            mih: 1,
            model: 1,
            feed_fetch: 1,
        })
        .unwrap();
        let other = limits.clone();
        let mih = limits.try_acquire(WorkKind::MihLookup).unwrap();
        assert!(matches!(
            other.try_acquire(WorkKind::MihLookup),
            Err(Busy::Mih)
        ));
        let model = other.try_acquire(WorkKind::Assistant).unwrap();
        assert!(matches!(
            limits.try_acquire(WorkKind::Research),
            Err(Busy::Costly)
        ));
        let feed = other.try_acquire(WorkKind::FeedFetch).unwrap();
        assert!(matches!(
            limits.try_acquire(WorkKind::FeedFetch),
            Err(Busy::FeedFetch)
        ));
        assert_eq!(
            limits.counts(),
            WorkCounts {
                active: 3,
                rejected: 3
            }
        );
        drop((mih, model, feed));
        assert_eq!(other.counts().active, 0);
    }

    #[test]
    fn embedding_runs_while_generation_holds_every_model_slot() {
        let limits = WorkLimits::new(LimitConfig::default()).unwrap();
        let translation = limits.try_acquire(WorkKind::NewsTranslation).unwrap();
        let brief = limits.try_acquire(WorkKind::DailyBrief).unwrap();
        assert!(matches!(limits.try_acquire(WorkKind::Research), Err(Busy::Model)));
        let embedding = limits.try_acquire(WorkKind::NewsEmbedding).unwrap();
        assert!(matches!(limits.try_acquire(WorkKind::NewsEmbedding), Err(Busy::Embedding)));
        let pools = limits.pools();
        let pool = |name| pools.iter().find(|p| p.name == name).copied().unwrap();
        assert_eq!(pool("model"), PoolUsage { name: "model", free: 0, total: 2 });
        assert_eq!(pool("embedding"), PoolUsage { name: "embedding", free: 0, total: 1 });
        drop((translation, brief, embedding));
    }

    #[test]
    fn invalid_limits_fail_at_startup() {
        assert!(WorkLimits::new(LimitConfig {
            costly: 0,
            ..LimitConfig::default()
        })
        .is_err());
        assert!(WorkLimits::new(LimitConfig {
            model: 5,
            ..LimitConfig::default()
        })
        .is_err());
        assert!(WorkLimits::new(LimitConfig {
            feed_fetch: 100,
            ..LimitConfig::default()
        })
        .is_err());
    }

    #[tokio::test]
    async fn cancelling_a_worker_releases_its_capacity() {
        let limits = WorkLimits::new(LimitConfig::default()).unwrap();
        let worker_limits = limits.clone();
        let (started, ready) = tokio::sync::oneshot::channel();
        let worker = tokio::spawn(async move {
            let _permit = worker_limits.try_acquire(WorkKind::MihLookup).unwrap();
            started.send(()).unwrap();
            std::future::pending::<()>().await;
        });
        ready.await.unwrap();
        assert_eq!(limits.counts().active, 1);
        worker.abort();
        worker.await.unwrap_err();
        assert_eq!(limits.counts().active, 0);
        assert!(limits.try_acquire(WorkKind::MihLookup).is_ok());
    }

    #[tokio::test]
    async fn panicking_worker_releases_its_capacity() {
        let limits = WorkLimits::new(LimitConfig::default()).unwrap();
        let worker_limits = limits.clone();
        let worker = tokio::spawn(async move {
            let _permit = worker_limits.try_acquire(WorkKind::Research).unwrap();
            panic!("worker failed");
        });
        assert!(worker.await.unwrap_err().is_panic());
        assert_eq!(limits.counts().active, 0);
        assert!(limits.try_acquire(WorkKind::Research).is_ok());
    }
}
