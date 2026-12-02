//! A host exit request needs a saved, frozen Notes session before irreversible work.
use std::sync::Mutex;
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ExitKind {
    Update { interactive: bool },
    Control,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ExitStatus {
    Requested,
    Granted,
    Denied,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ExitRequest {
    pub id: u64,
    pub kind: ExitKind,
    pub status: ExitStatus,
}
#[derive(Default)]
struct State {
    next: u64,
    current: Option<ExitRequest>,
}
#[derive(Default)]
pub struct ExitPermit(Mutex<State>);
impl ExitPermit {
    pub fn request(&self, kind: ExitKind) -> ExitRequest {
        let mut s = self.0.lock().unwrap();
        if let Some(r) = s.current.filter(|r| r.kind == kind) {
            return r;
        }
        s.next += 1;
        let r = ExitRequest {
            id: s.next,
            kind,
            status: ExitStatus::Requested,
        };
        s.current = Some(r);
        r
    }
    pub fn current(&self) -> Option<ExitRequest> {
        self.0.lock().unwrap().current
    }
    pub fn grant(&self, id: u64) -> bool {
        self.complete(id, ExitStatus::Granted)
    }
    pub fn reject(&self, id: u64) -> bool {
        self.complete(id, ExitStatus::Denied)
    }
    fn complete(&self, id: u64, status: ExitStatus) -> bool {
        let mut s = self.0.lock().unwrap();
        let Some(r) = s
            .current
            .as_mut()
            .filter(|r| r.id == id && r.status == ExitStatus::Requested)
        else {
            return false;
        };
        r.status = status;
        true
    }
    pub fn cancel(&self, id: u64) {
        let mut s = self.0.lock().unwrap();
        if s.current.is_some_and(|r| r.id == id) {
            s.current = None;
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn stale_save_permission_cannot_authorize_a_new_exit() {
        let gate = ExitPermit::default();
        let old = gate.request(ExitKind::Update { interactive: false });
        gate.cancel(old.id);
        let new = gate.request(ExitKind::Update { interactive: true });
        assert!(!gate.grant(old.id));
        assert_eq!(gate.current().unwrap().status, ExitStatus::Requested);
        assert!(gate.reject(new.id));
        assert!(!gate.grant(new.id));
        gate.cancel(new.id);
        let retry = gate.request(ExitKind::Control);
        assert!(gate.grant(retry.id));
        assert_eq!(gate.current().unwrap().status, ExitStatus::Granted);
    }
}
