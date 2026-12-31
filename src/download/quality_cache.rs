use super::{adapters::current_page::PreparedDiscovery, process_supervisor::Control, quality::QualityOptions};
use std::{sync::{Mutex, MutexGuard, TryLockError}, time::{Duration, Instant}};

pub(crate) fn validate_context(context: Option<&str>) -> Result<(), String> {
    if context.is_some_and(|value| value.len()!=64 || !value.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))) {
        return Err("E_INVALID_REQUEST".into());
    }
    Ok(())
}
pub(crate) fn key(context: Option<&str>, parts: &[&[u8]]) -> Option<[u8;32]> {
    use sha2::{Digest, Sha256};
    let mut hash=Sha256::new();
    hash.update(context?.as_bytes());
    for part in parts { hash.update((part.len() as u64).to_le_bytes()); hash.update(part); }
    Some(hash.finalize().into())
}
// Store only the identity behind a short code. Never reuse its formats or grant.
pub(crate) fn share_key(accepted: &super::request::Accepted) -> Option<[u8;32]> {
    if matches!(accepted.object, super::request::Object::BilibiliShort { .. })
        || super::adapters::anonymous::is_short_link(&accepted.intent.url) {
        key(Some("share"), &[accepted.object.provisional_key().as_bytes()])
    } else { None }
}
// The bridge supplies a constraint only. Normal identity admission still has to
// independently attest the destination before the first media request.
pub(crate) fn valid_binding(accepted: &super::request::Accepted, expected: &str) -> bool {
    if let super::request::Object::BilibiliShort { part, .. } = &accepted.object {
        return expected.strip_prefix("bilibili:").and_then(|s| s.split_once(':')).is_some_and(|(id, p)| {
            super::request::valid_bv(id) && p.parse::<u64>().is_ok_and(|n| n > 0 && n.to_string() == p && part.is_none_or(|v| v == n))
        });
    }
    super::adapters::anonymous::Target::parse(&accepted.intent.url).is_some_and(|target| {
        target.work.is_none() && expected.strip_prefix(&format!("current-work:{}:", accepted.diagnostic_site()))
            .is_some_and(|digest| validate_context(Some(digest)).is_ok())
    })
}
struct Entry { key: [u8;32], until: Instant, summary: QualityOptions, prepared: Option<PreparedDiscovery> }
#[derive(Default)]
pub(crate) struct QualityCache { gate: Mutex<()>, entries: Mutex<Vec<Entry>>, #[cfg(test)] pub(crate) parses: std::sync::atomic::AtomicUsize }
impl QualityCache {
    #[cfg(test)] pub(crate) fn expire_for_test(&self) {for entry in super::lock(&self.entries).iter_mut(){entry.until=Instant::now()-Duration::from_secs(1);}}
    pub(crate) fn query_guard(&self, control: &Control) -> Result<MutexGuard<'_, ()>, String> {
        loop {
            if control.is_cancelled() { return Err("E_CANCELLED".into()); }
            match self.gate.try_lock() {
                Ok(guard)=>return Ok(guard),
                Err(TryLockError::Poisoned(error))=>return Ok(error.into_inner()),
                Err(TryLockError::WouldBlock)=>std::thread::sleep(Duration::from_millis(20)),
            }
        }
    }
    pub(crate) fn clear(&self) {super::lock(&self.entries).clear();}
    pub(crate) fn prune(&self) {
        let now=Instant::now();let mut entries=super::lock(&self.entries);
        entries.retain(|entry| entry.until>now);
        for entry in entries.iter_mut() { if entry.prepared.as_ref().is_some_and(|p| p.until<=now) { entry.prepared.take(); } }
    }
    pub(crate) fn summary(&self, key: Option<[u8;32]>) -> Option<QualityOptions> {
        let key=key?;self.prune();super::lock(&self.entries).iter().find(|entry|entry.key==key).map(|entry|entry.summary.clone())
    }
    pub(crate) fn store(&self, key: Option<[u8;32]>, summary: QualityOptions, prepared: Option<PreparedDiscovery>, lifetime: Duration) {
        let Some(key)=key else{return};
        if summary.reason.is_some() || summary.levels.is_empty() || lifetime.is_zero() {return;}
        self.prune();let mut entries=super::lock(&self.entries);entries.retain(|entry|entry.key!=key);
        if entries.len()>=8 {entries.remove(0);}
        entries.push(Entry{key,until:Instant::now()+lifetime.min(Duration::from_secs(600)),summary,prepared});
    }
    pub(crate) fn take_prepared(&self, key: Option<[u8;32]>) -> Option<PreparedDiscovery> {
        let key=key?;self.prune();let mut entries=super::lock(&self.entries);let index=entries.iter().position(|entry|entry.key==key)?;entries.remove(index).prepared.take()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::download::{quality::QualityOptions, request::Quality};
    use std::sync::{Arc, atomic::{AtomicUsize, Ordering}};
    fn summary()->QualityOptions { QualityOptions::from_rows(Quality::Balanced,[(Some(1920),Some(1080),serde_json::json!("aac"))]) }
    #[test]fn phase5_cache_merges_concurrent_parses_and_invalidates_inputs_expiry_and_failure() {
        let cache=Arc::new(QualityCache::default());let calls=Arc::new(AtomicUsize::new(0));
        let context="a".repeat(64);let digest=key(Some(&context),&[b"capture",b"component",b"authorization"]);
        let workers:Vec<_>=(0..4).map(|_|{let cache=cache.clone();let calls=calls.clone();std::thread::spawn(move||{
            let _guard=cache.query_guard(&Control::default()).unwrap();
            if cache.summary(digest).is_none(){calls.fetch_add(1,Ordering::SeqCst);std::thread::sleep(Duration::from_millis(20));cache.store(digest,summary(),None,Duration::from_secs(600));}
            cache.summary(digest).unwrap()
        })}).collect();
        for worker in workers {assert_eq!(worker.join().unwrap().levels[0].short_edge,1080);}
        assert_eq!(calls.load(Ordering::SeqCst),1);
        for changed in [key(Some(&"b".repeat(64)),&[b"capture",b"component",b"authorization"]),key(Some(&context),&[b"new-capture",b"component",b"authorization"]),key(Some(&context),&[b"capture",b"new-component",b"authorization"]),key(Some(&context),&[b"capture",b"component",b"new-authorization"]),None] {assert!(cache.summary(changed).is_none());}
        super::super::lock(&cache.entries)[0].until=Instant::now()-Duration::from_secs(1);assert!(cache.summary(digest).is_none());
        cache.store(digest,QualityOptions::empty(Quality::Balanced,"failed"),None,Duration::from_secs(600));assert!(cache.summary(digest).is_none());
        assert!(validate_context(Some(&"A".repeat(64))).is_err());assert!(validate_context(Some("a")).is_err());
    }
    #[test]fn phase5_cache_waiter_cancellation_does_not_cancel_owner() {
        let cache=Arc::new(QualityCache::default());let owner=Control::default();let _guard=cache.query_guard(&owner).unwrap();let waiter=Control::default();let cancel=waiter.clone();
        let other=cache.clone();let worker=std::thread::spawn(move||other.query_guard(&waiter).err().unwrap());cancel.cancel();
        assert_eq!(worker.join().unwrap(),"E_CANCELLED");assert!(!owner.is_cancelled());
    }
}
