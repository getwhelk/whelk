use crate::lock::LockRecover;
use std::collections::HashMap;
use std::sync::Arc;

use whelk_connectors::Connector;

#[derive(Clone, Default)]
pub struct GatewayPool {
    live: Arc<std::sync::Mutex<HashMap<String, Arc<dyn Connector>>>>,
    spawning: Arc<std::sync::Mutex<HashMap<String, Arc<tokio::sync::Mutex<()>>>>>,
}

impl GatewayPool {
    pub fn new() -> Self {
        Self::default()
    }

    pub async fn ensure<F, Fut, E>(&self, id: &str, spawn: F) -> Result<Arc<dyn Connector>, E>
    where
        F: FnOnce() -> Fut,
        Fut: std::future::Future<Output = Result<Arc<dyn Connector>, E>>,
    {
        if let Some(existing) = self.healthy(id) {
            return Ok(existing);
        }

        let gate = self.gate(id);
        let _guard = gate.lock().await;

        if let Some(existing) = self.healthy(id) {
            return Ok(existing);
        }

        let connector = spawn().await?;
        self.live
            .lock_recover()
            .insert(id.to_string(), connector.clone());
        Ok(connector)
    }

    fn healthy(&self, id: &str) -> Option<Arc<dyn Connector>> {
        let mut live = self.live.lock_recover();
        match live.get(id) {
            Some(existing) if existing.healthy() => Some(existing.clone()),
            Some(_) => {
                live.remove(id);
                None
            }
            None => None,
        }
    }

    fn gate(&self, id: &str) -> Arc<tokio::sync::Mutex<()>> {
        self.spawning
            .lock_recover()
            .entry(id.to_string())
            .or_default()
            .clone()
    }

    pub fn reap(&self) -> Vec<String> {
        let mut live = self.live.lock_recover();
        let dead: Vec<String> = live
            .iter()
            .filter(|(_, connector)| !connector.healthy())
            .map(|(id, _)| id.clone())
            .collect();
        for id in &dead {
            live.remove(id);
        }
        dead
    }

    pub fn len(&self) -> usize {
        self.live.lock_recover().len()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
    use whelk_connectors::{ConnectorError, ConnectorTool};

    struct Stub {
        alive: Arc<AtomicBool>,
    }

    fn stub() -> (Arc<dyn Connector>, Arc<AtomicBool>) {
        let alive = Arc::new(AtomicBool::new(true));
        (
            Arc::new(Stub {
                alive: alive.clone(),
            }),
            alive,
        )
    }

    impl Connector for Stub {
        fn egress(&self) -> whelk_connectors::egress_guard::HostPolicy {
            whelk_connectors::egress_guard::HostPolicy::NoHost
        }

        fn id(&self) -> &str {
            "stub"
        }
        fn badged(&self) -> bool {
            true
        }
        fn tools(&self) -> Vec<ConnectorTool> {
            Vec::new()
        }
        fn call(&self, _tool: &str, _args: &serde_json::Value) -> Result<String, ConnectorError> {
            Ok(String::new())
        }
        fn healthy(&self) -> bool {
            self.alive.load(Ordering::SeqCst)
        }
    }

    #[tokio::test]
    async fn a_connector_is_spawned_once_and_then_reused() {
        let pool = GatewayPool::new();
        let spawns = AtomicUsize::new(0);
        for _ in 0..3 {
            pool.ensure("notion", || async {
                spawns.fetch_add(1, Ordering::SeqCst);
                Ok::<_, ()>(stub().0)
            })
            .await
            .unwrap();
        }
        assert_eq!(spawns.load(Ordering::SeqCst), 1);
        assert_eq!(pool.len(), 1);
    }

    #[tokio::test]
    async fn a_dead_connector_is_replaced_on_the_next_request() {
        let pool = GatewayPool::new();
        let (first, alive) = stub();
        pool.ensure("notion", || async { Ok::<_, ()>(first) })
            .await
            .unwrap();

        alive.store(false, Ordering::SeqCst);

        let spawned_again = AtomicBool::new(false);
        let second = pool
            .ensure("notion", || async {
                spawned_again.store(true, Ordering::SeqCst);
                Ok::<_, ()>(stub().0)
            })
            .await
            .unwrap();
        assert!(spawned_again.load(Ordering::SeqCst));
        assert!(second.healthy());
        assert_eq!(pool.len(), 1);
    }

    #[tokio::test]
    async fn a_failed_spawn_is_not_cached() {
        let pool = GatewayPool::new();
        let failed = pool
            .ensure("notion", || async { Err::<Arc<dyn Connector>, _>("boom") })
            .await;
        assert!(failed.is_err());
        assert!(pool.is_empty());

        let recovered = pool
            .ensure("notion", || async { Ok::<_, &str>(stub().0) })
            .await;
        assert!(recovered.is_ok());
    }

    #[tokio::test]
    async fn a_hung_connector_does_not_block_a_different_one() {
        let pool = GatewayPool::new();
        let hung = pool.clone();

        let blocked = tokio::spawn(async move {
            hung.ensure("hangs", || async {
                tokio::time::sleep(std::time::Duration::from_secs(30)).await;
                Ok::<_, ()>(stub().0)
            })
            .await
        });

        tokio::task::yield_now().await;

        let other = tokio::time::timeout(
            std::time::Duration::from_secs(2),
            pool.ensure("healthy", || async { Ok::<_, ()>(stub().0) }),
        )
        .await;
        assert!(
            matches!(other, Ok(Ok(_))),
            "a hung connector must not block an unrelated one"
        );

        blocked.abort();
    }

    #[tokio::test]
    async fn reaping_drops_only_the_dead() {
        let pool = GatewayPool::new();
        let (dead, alive) = stub();
        pool.ensure("notion", || async { Ok::<_, ()>(dead) })
            .await
            .unwrap();
        pool.ensure("drive", || async { Ok::<_, ()>(stub().0) })
            .await
            .unwrap();

        alive.store(false, Ordering::SeqCst);

        assert_eq!(pool.reap(), vec!["notion".to_string()]);
        assert_eq!(pool.len(), 1);
    }
}
