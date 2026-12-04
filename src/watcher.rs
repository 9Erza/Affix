// SPDX-License-Identifier: GPL-3.0-only
//! Watcher: one process list per tick (a full snapshot only when a PID is new),
//! name lookup in the rule set, changes only for new instances. Drift check every 10 s, at most 5 re-applies
//! per instance, then Affix leaves it alone (docs/PLAN.md "Watcher").
//!
//! `Engine` is the pure state machine; Windows sits behind `Backend`.

use std::collections::{HashMap, HashSet};
use std::time::Duration;

use crate::process::{Baseline, InstanceKey, Outcome};
use crate::rules::{CompiledRule, RuleSet};

pub const DRIFT_CHECK: Duration = Duration::from_secs(10);
pub const MAX_DRIFT_REAPPLIES: u32 = 5;
/// The same (exe, reason) problem is reported at most once in this time.
pub const REPORT_REPEAT: Duration = Duration::from_secs(60);

/// A full snapshot is taken at least this often, whatever the PID list says.
pub const FULL_REFRESH: Duration = Duration::from_secs(60);

/// The last full snapshot, reused while no process has started.
///
/// A snapshot costs milliseconds of CPU, a PID list about a hundredth of that.
/// New processes join the end of the list, so it is reused only while the list
/// is the previous one with some entries removed: a new PID, or a reused one
/// that moved, forces a snapshot. Not seen by this: the last PID of the list
/// exiting and being reused within one tick; `FULL_REFRESH` bounds that.
#[derive(Default)]
pub struct ProcessList {
    ids: Vec<u32>,
    list: Vec<(u32, String)>,
    taken: Option<Duration>,
}

impl ProcessList {
    /// `ids` = current PIDs, None when they could not be listed.
    pub fn update(
        &mut self,
        ids: Option<Vec<u32>>,
        now: Duration,
        snapshot: impl FnOnce() -> Result<Vec<(u32, String)>, u32>,
    ) -> Result<&[(u32, String)], u32> {
        let fresh = self
            .taken
            .is_some_and(|at| now.saturating_sub(at) < FULL_REFRESH);
        match ids {
            Some(ids) if fresh && only_removed(&self.ids, &ids) => {
                if ids.len() != self.ids.len() {
                    let alive: HashSet<u32> = ids.iter().copied().collect();
                    self.list.retain(|(pid, _)| alive.contains(pid));
                    self.ids = ids;
                }
            }
            ids => {
                self.taken = None;
                self.list = snapshot()?;
                // Listed before the snapshot: a process started in between
                // looks new next time, which only costs one more snapshot.
                self.taken = ids.is_some().then_some(now);
                self.ids = ids.unwrap_or_default();
            }
        }
        Ok(&self.list)
    }
}

/// True when `now` is `before` with zero or more entries removed.
fn only_removed(before: &[u32], now: &[u32]) -> bool {
    let mut before = before.iter();
    now.iter().all(|pid| before.any(|old| old == pid))
}

/// Result of verifying and changing one process on a single handle.
#[derive(Debug, Clone)]
pub enum Report {
    /// The process ended before it could be examined.
    Gone,
    /// No rule matches this instance (e.g. a different path).
    NoRule { created: u64 },
    Done {
        /// None when the process could not even be queried.
        created: Option<u64>,
        rule: Option<CompiledRule>,
        outcome: Outcome,
        /// State read before the change, when one was attempted.
        baseline: Option<Baseline>,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Drift {
    InPlace,
    Drifted,
    /// Ended, or the PID now belongs to another process.
    Gone,
    Unreadable,
}

pub trait Backend {
    /// `expected` is the creation time seen earlier; a different one is refused.
    fn apply(&mut self, pid: u32, exe: &str, rules: &RuleSet, expected: Option<u64>) -> Report;
    fn check(&mut self, key: &InstanceKey, rule: &CompiledRule) -> Drift;
    /// Puts the original state back. None when that instance no longer exists.
    fn restore(&mut self, key: &InstanceKey, exe: &str, baseline: &Baseline) -> Option<Outcome>;
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EventKind {
    Status(Outcome),
    /// "Pause" or "Restore all"; `Applied` means the original state is back.
    Restored(Outcome),
    /// Drift found; this is re-apply number N.
    Reapply(u32),
    Fighting,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Event {
    pub pid: u32,
    pub exe: String,
    pub kind: EventKind,
}

#[derive(Debug)]
enum State {
    /// No rule matches: never opened again.
    Ignored,
    /// Not fully applied yet: retried on the next tick.
    Pending,
    Applied {
        checked: Duration,
        rule: CompiledRule,
    },
    Fighting,
    /// Put back by "Restore all": left alone until the program restarts.
    Released,
}

/// What the settings window shows for one live instance.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Live {
    pub pid: u32,
    pub exe: String,
    pub state: LiveState,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LiveState {
    Status(Outcome),
    Fighting,
    /// Put back by "Restore all".
    Restored,
}

#[derive(Debug)]
struct Instance {
    exe: String,
    created: Option<u64>,
    state: State,
    reapplies: u32,
    /// State before the first change, for "Pause" and "Restore all".
    baseline: Option<Baseline>,
    /// Result of the last attempt, for the settings window.
    last: Option<Outcome>,
}

pub struct Engine {
    rules: RuleSet,
    interval: Duration,
    instances: HashMap<u32, Instance>,
    reported: HashMap<(String, Outcome), Duration>,
}

impl Engine {
    pub fn new(rules: RuleSet, interval: Duration) -> Self {
        Self {
            rules,
            interval,
            instances: HashMap::new(),
            reported: HashMap::new(),
        }
    }

    /// One tick. `snapshot` = (PID, file name) of every process; `now` is the
    /// time since an arbitrary start.
    pub fn tick(
        &mut self,
        snapshot: &[(u32, String)],
        now: Duration,
        backend: &mut impl Backend,
    ) -> Vec<Event> {
        let alive: HashSet<(u32, &str)> = snapshot
            .iter()
            .map(|(pid, exe)| (*pid, exe.as_str()))
            .collect();
        self.instances
            .retain(|pid, i| alive.contains(&(*pid, i.exe.as_str())));

        let mut events = Vec::new();
        for (pid, exe) in snapshot {
            if self.rules.has_name(exe) {
                self.visit(*pid, exe, now, backend, &mut events);
            }
        }
        events
    }

    pub fn interval(&self) -> Duration {
        self.interval
    }

    /// No rule: nothing to watch.
    pub fn is_idle(&self) -> bool {
        self.rules.is_empty()
    }

    /// New rules from the settings window. Changed instances get their
    /// original state back first, then every process is judged again.
    pub fn reload(
        &mut self,
        rules: RuleSet,
        interval: Duration,
        backend: &mut impl Backend,
    ) -> Vec<Event> {
        let events = self.restore(false, backend);
        self.instances.clear();
        self.reported.clear();
        self.rules = rules;
        self.interval = interval;
        events
    }

    /// Instances a rule is about, by PID.
    pub fn live(&self) -> Vec<Live> {
        let mut out: Vec<Live> = self
            .instances
            .iter()
            .filter_map(|(&pid, i)| {
                let state = match i.state {
                    State::Ignored => return None,
                    State::Fighting => LiveState::Fighting,
                    State::Released => LiveState::Restored,
                    State::Pending | State::Applied { .. } => LiveState::Status(i.last.clone()?),
                };
                Some(Live {
                    pid,
                    exe: i.exe.clone(),
                    state,
                })
            })
            .collect();
        out.sort_by_key(|l| l.pid);
        out
    }

    /// Puts every changed instance back (identity verified by the backend).
    /// `release`: leave them alone until they restart ("Restore all");
    /// otherwise they are applied again on the next tick ("Pause").
    pub fn restore(&mut self, release: bool, backend: &mut impl Backend) -> Vec<Event> {
        let mut events = Vec::new();
        self.instances.retain(|&pid, instance| {
            let (Some(created), Some(baseline)) = (instance.created, &instance.baseline) else {
                return true;
            };
            let key = InstanceKey { pid, created };
            let Some(outcome) = backend.restore(&key, &instance.exe, baseline) else {
                return false;
            };
            // Put back: the next change takes a fresh baseline, so a second
            // restore cannot undo what the user changed in between.
            if outcome == Outcome::Applied {
                instance.baseline = None;
            }
            events.push(Event {
                pid,
                exe: instance.exe.clone(),
                kind: EventKind::Restored(outcome),
            });
            instance.reapplies = 0;
            instance.last = None;
            instance.state = if release {
                State::Released
            } else {
                State::Pending
            };
            true
        });
        events
    }

    fn visit(
        &mut self,
        pid: u32,
        exe: &str,
        now: Duration,
        backend: &mut impl Backend,
        events: &mut Vec<Event>,
    ) {
        let event = |kind| Event {
            pid,
            exe: exe.to_owned(),
            kind,
        };
        let instance = self.instances.entry(pid).or_insert_with(|| Instance {
            exe: exe.to_owned(),
            created: None,
            state: State::Pending,
            reapplies: 0,
            baseline: None,
            last: None,
        });

        match &mut instance.state {
            State::Ignored | State::Fighting | State::Released => return,
            State::Pending => {}
            State::Applied { checked, rule } => {
                // Checked on the last tick that still keeps the 10 s promise.
                if now.saturating_sub(*checked) + self.interval <= DRIFT_CHECK {
                    return;
                }
                let Some(created) = instance.created else {
                    return;
                };
                match backend.check(&InstanceKey { pid, created }, rule) {
                    Drift::InPlace | Drift::Unreadable => {
                        *checked = now;
                        return;
                    }
                    Drift::Gone => {
                        self.instances.remove(&pid);
                        return;
                    }
                    Drift::Drifted if instance.reapplies >= MAX_DRIFT_REAPPLIES => {
                        instance.state = State::Fighting;
                        events.push(event(EventKind::Fighting));
                        return;
                    }
                    Drift::Drifted => {
                        instance.reapplies += 1;
                        events.push(event(EventKind::Reapply(instance.reapplies)));
                        instance.state = State::Pending;
                    }
                }
            }
        }

        let outcome = match backend.apply(pid, exe, &self.rules, instance.created) {
            Report::Gone => {
                self.instances.remove(&pid);
                return;
            }
            Report::NoRule { created } => {
                instance.created = Some(created);
                instance.state = State::Ignored;
                return;
            }
            Report::Done {
                created,
                rule,
                outcome,
                baseline,
            } => {
                instance.created = instance.created.or(created);
                if instance.baseline.is_none() {
                    instance.baseline = baseline;
                }
                // Only a full success is cached as done.
                instance.last = Some(outcome.clone());
                if let (Outcome::Applied, Some(rule)) = (&outcome, rule) {
                    instance.state = State::Applied { checked: now, rule };
                }
                outcome
            }
        };
        // Another process took the PID: start over on the next tick.
        if outcome == Outcome::IdentityMismatch {
            self.instances.remove(&pid);
        }
        if outcome == Outcome::Applied || self.may_report(exe, &outcome, now) {
            events.push(event(EventKind::Status(outcome)));
        }
    }

    fn may_report(&mut self, exe: &str, outcome: &Outcome, now: Duration) -> bool {
        self.reported
            .retain(|_, at| now.saturating_sub(*at) < REPORT_REPEAT);
        let key = (exe.to_lowercase(), outcome.clone());
        if self.reported.contains_key(&key) {
            return false;
        }
        self.reported.insert(key, now);
        true
    }
}

#[cfg(windows)]
pub use win::{Control, spawn};

/// Requests from the tray to the watcher thread.
#[derive(Debug, Clone)]
pub enum Command {
    /// Put everything back and stop watching.
    Pause,
    Resume,
    RestoreAll,
    /// Rules saved in the settings window.
    Reload(RuleSet, Duration),
}

#[cfg(windows)]
mod win {
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::{Arc, Mutex, PoisonError};
    use std::thread::{self, JoinHandle};
    use std::time::{Duration, Instant};

    use windows::Win32::Foundation::{CloseHandle, HANDLE, WAIT_OBJECT_0, WAIT_TIMEOUT};
    use windows::Win32::System::Threading::{
        CreateEventW, INFINITE, SetEvent, WaitForMultipleObjects,
    };

    use super::{Command, Engine, Event, Live, ProcessList};
    use crate::process::WindowsBackend;

    struct Signal(HANDLE);

    // SAFETY: an event handle may be used from any thread.
    unsafe impl Send for Signal {}
    // SAFETY: signalling and waiting on an event are thread-safe.
    unsafe impl Sync for Signal {}

    impl Signal {
        fn new(manual_reset: bool) -> windows::core::Result<Self> {
            // SAFETY: no security attributes and no name.
            unsafe { CreateEventW(None, manual_reset, false, None) }.map(Self)
        }

        fn set(&self) {
            // SAFETY: the handle is open as long as `self` lives.
            let _ = unsafe { SetEvent(self.0) };
        }
    }

    impl Drop for Signal {
        fn drop(&mut self) {
            // SAFETY: the handle is owned by this value and closed once.
            let _ = unsafe { CloseHandle(self.0) };
        }
    }

    /// Wakes the watcher thread at once: to stop it, or to run a command.
    pub struct Control {
        stop: Signal,
        wake: Signal,
        commands: Mutex<Vec<Command>>,
        /// Filled by the thread only while the settings window is open.
        publish: AtomicBool,
        live: Mutex<Vec<Live>>,
        paused: AtomicBool,
    }

    impl Control {
        pub fn new() -> windows::core::Result<Self> {
            Ok(Self {
                stop: Signal::new(true)?,
                wake: Signal::new(false)?,
                commands: Mutex::new(Vec::new()),
                publish: AtomicBool::new(false),
                live: Mutex::new(Vec::new()),
                paused: AtomicBool::new(false),
            })
        }

        /// For the console control handler; valid while `self` lives.
        pub fn stop_handle(&self) -> HANDLE {
            self.stop.0
        }

        pub fn stop(&self) {
            self.stop.set();
        }

        pub fn send(&self, command: Command) {
            self.commands
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .push(command);
            self.wake.set();
        }

        /// Starts or stops keeping the list of live instances.
        pub fn publish(&self, on: bool) {
            self.publish.store(on, Ordering::Relaxed);
            if on {
                self.wake.set();
            } else {
                *self.live.lock().unwrap_or_else(PoisonError::into_inner) = Vec::new();
            }
        }

        pub fn live(&self) -> Vec<Live> {
            self.live
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .clone()
        }

        pub fn paused(&self) -> bool {
            self.paused.load(Ordering::Relaxed)
        }

        fn set_live(&self, engine: &Engine) {
            if self.publish.load(Ordering::Relaxed) {
                *self.live.lock().unwrap_or_else(PoisonError::into_inner) = engine.live();
            }
        }

        fn take(&self) -> Vec<Command> {
            std::mem::take(&mut *self.commands.lock().unwrap_or_else(PoisonError::into_inner))
        }

        /// None = until woken. True when the thread should stop. A failed
        /// wait also stops it, so the loop can never spin.
        fn wait(&self, timeout: Option<Duration>) -> bool {
            let ms = timeout.map_or(INFINITE, |t| {
                u32::try_from(t.as_millis()).unwrap_or(INFINITE - 1)
            });
            // SAFETY: both handles are open as long as `self` lives.
            let result = unsafe { WaitForMultipleObjects(&[self.stop.0, self.wake.0], false, ms) };
            result != WAIT_TIMEOUT && result.0 != WAIT_OBJECT_0.0 + 1
        }
    }

    /// Starts the watcher thread. `sink` receives every event; a failed
    /// snapshot arrives as Err(code), at most once a minute.
    pub fn spawn(
        mut engine: Engine,
        mut backend: WindowsBackend,
        control: Arc<Control>,
        mut sink: impl FnMut(Result<Event, u32>) + Send + 'static,
    ) -> std::io::Result<JoinHandle<()>> {
        thread::Builder::new()
            .name("watcher".into())
            .spawn(move || {
                let start = Instant::now();
                let mut snapshot_error: Option<Instant> = None;
                let mut processes = ProcessList::default();
                let mut paused = false;
                let mut stopping = false;
                loop {
                    // Also run when stopping: a restore asked for just before
                    // "Quit" must not be lost.
                    for command in control.take() {
                        let events = match command {
                            Command::Pause => {
                                paused = true;
                                engine.restore(false, &mut backend)
                            }
                            Command::Resume => {
                                paused = false;
                                Vec::new()
                            }
                            Command::RestoreAll => engine.restore(!paused, &mut backend),
                            Command::Reload(rules, interval) => {
                                engine.reload(rules, interval, &mut backend)
                            }
                        };
                        events.into_iter().for_each(|e| sink(Ok(e)));
                    }
                    if stopping {
                        break;
                    }
                    // Paused: no process list, no wake-ups.
                    let active = !paused && !engine.is_idle();
                    if active {
                        let now = start.elapsed();
                        match processes.update(
                            crate::process::pids(),
                            now,
                            crate::process::snapshot,
                        ) {
                            Ok(list) => engine
                                .tick(list, now, &mut backend)
                                .into_iter()
                                .for_each(|e| sink(Ok(e))),
                            Err(code) => {
                                if snapshot_error
                                    .is_none_or(|at| at.elapsed() >= super::REPORT_REPEAT)
                                {
                                    snapshot_error = Some(Instant::now());
                                    sink(Err(code));
                                }
                            }
                        }
                    }
                    control.paused.store(paused, Ordering::Relaxed);
                    control.set_live(&engine);
                    stopping = control.wait(active.then(|| engine.interval()));
                }
            })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::{Mode, Rule};

    const TICK: Duration = Duration::from_secs(2);

    fn rules() -> RuleSet {
        let rule = Rule {
            exe: "game.exe".into(),
            path: None,
            mode: Mode::Affinity,
            cpus: vec![0],
            enabled: true,
        };
        RuleSet::compile(&[rule], &[(0, 256), (1, 257)], r"C:\Windows").0
    }

    struct Fake {
        outcome: Outcome,
        drift: Drift,
        created: u64,
        applies: Vec<u32>,
        checks: u32,
        restores: Vec<u32>,
    }

    impl Default for Fake {
        fn default() -> Self {
            Self {
                outcome: Outcome::Applied,
                drift: Drift::InPlace,
                created: 1,
                applies: Vec::new(),
                checks: 0,
                restores: Vec::new(),
            }
        }
    }

    impl Backend for Fake {
        fn apply(&mut self, pid: u32, exe: &str, rules: &RuleSet, expected: Option<u64>) -> Report {
            self.applies.push(pid);
            let outcome = if expected.is_some_and(|e| e != self.created) {
                Outcome::IdentityMismatch
            } else {
                self.outcome.clone()
            };
            Report::Done {
                created: Some(self.created),
                rule: rules.select(exe, None).cloned(),
                outcome,
                baseline: Some(Baseline {
                    affinity: 3,
                    cpu_set_ids: Vec::new(),
                }),
            }
        }

        fn restore(&mut self, key: &InstanceKey, _: &str, _: &Baseline) -> Option<Outcome> {
            self.restores.push(key.pid);
            (key.created == self.created).then_some(Outcome::Applied)
        }

        fn check(&mut self, _: &InstanceKey, _: &CompiledRule) -> Drift {
            self.checks += 1;
            self.drift
        }
    }

    fn run(engine: &mut Engine, fake: &mut Fake, ticks: std::ops::Range<u32>) -> Vec<EventKind> {
        let list = [(10, "Game.exe".to_string()), (11, "other.exe".to_string())];
        ticks
            .flat_map(|n| engine.tick(&list, TICK * n, fake))
            .map(|e| e.kind)
            .collect()
    }

    #[test]
    fn applies_a_new_instance_once() {
        let (mut engine, mut fake) = (Engine::new(rules(), TICK), Fake::default());
        let events = run(&mut engine, &mut fake, 0..4);
        assert_eq!(events, [EventKind::Status(Outcome::Applied)]);
        assert_eq!(fake.applies, [10]);
        assert_eq!(fake.checks, 0);
    }

    #[test]
    fn a_restarted_program_is_applied_again() {
        let (mut engine, mut fake) = (Engine::new(rules(), TICK), Fake::default());
        run(&mut engine, &mut fake, 0..1);
        engine.tick(&[], TICK, &mut fake);
        run(&mut engine, &mut fake, 2..3);
        assert_eq!(fake.applies, [10, 10]);
    }

    #[test]
    fn drift_is_checked_within_ten_seconds() {
        let (mut engine, mut fake) = (Engine::new(rules(), TICK), Fake::default());
        run(&mut engine, &mut fake, 0..5);
        assert_eq!(fake.checks, 0);
        run(&mut engine, &mut fake, 5..6);
        assert_eq!(fake.checks, 1);
    }

    #[test]
    fn gives_up_after_five_reapplies() {
        let (mut engine, mut fake) = (Engine::new(rules(), TICK), Fake::default());
        fake.drift = Drift::Drifted;
        let events = run(&mut engine, &mut fake, 0..100);
        let reapplies = events
            .iter()
            .filter(|e| matches!(e, EventKind::Reapply(_)))
            .count();
        assert_eq!(reapplies, 5);
        assert_eq!(events.last(), Some(&EventKind::Fighting));
        assert_eq!(fake.applies.len(), 6);
        assert_eq!(fake.checks, 6);
    }

    #[test]
    fn failures_are_retried_but_reported_once_a_minute() {
        let (mut engine, mut fake) = (Engine::new(rules(), TICK), Fake::default());
        fake.outcome = Outcome::NeedsAdmin;
        // Ticks at 0..=62 s.
        let events = run(&mut engine, &mut fake, 0..32);
        assert_eq!(events.len(), 2);
        assert_eq!(fake.applies.len(), 32);
    }

    #[test]
    fn a_partial_result_is_retried_until_applied() {
        let (mut engine, mut fake) = (Engine::new(rules(), TICK), Fake::default());
        fake.outcome = Outcome::Partial("reason.affinity_not_widened");
        run(&mut engine, &mut fake, 0..2);
        fake.outcome = Outcome::Applied;
        run(&mut engine, &mut fake, 2..4);
        assert_eq!(fake.applies.len(), 3);
    }

    /// Returns (a snapshot was taken, listed PIDs).
    fn update(processes: &mut ProcessList, ids: &[u32], secs: u64) -> (bool, Vec<u32>) {
        let mut taken = false;
        let list = processes
            .update(Some(ids.to_vec()), Duration::from_secs(secs), || {
                taken = true;
                Ok(ids.iter().map(|&pid| (pid, "a.exe".into())).collect())
            })
            .expect("list")
            .iter()
            .map(|(pid, _)| *pid)
            .collect();
        (taken, list)
    }

    #[test]
    fn the_snapshot_is_reused_until_a_process_starts() {
        let mut p = ProcessList::default();
        assert_eq!(update(&mut p, &[4, 8, 12], 0), (true, vec![4, 8, 12]));
        assert_eq!(update(&mut p, &[4, 8, 12], 2), (false, vec![4, 8, 12]));
        // An exit only drops the entry.
        assert_eq!(update(&mut p, &[4, 12], 4), (false, vec![4, 12]));
        assert_eq!(update(&mut p, &[4, 12, 16], 6), (true, vec![4, 12, 16]));
        // PID 4 exited and was reused: it is now at the end.
        assert!(update(&mut p, &[12, 16, 4], 8).0);
    }

    #[test]
    fn a_full_snapshot_is_taken_every_minute_and_after_errors() {
        let mut p = ProcessList::default();
        update(&mut p, &[4], 0);
        assert!(!update(&mut p, &[4], 59).0);
        assert!(update(&mut p, &[4], 60).0);
        let failed = p.update(Some(vec![4, 8]), Duration::from_secs(61), || Err(5));
        assert_eq!(failed.err(), Some(5));
        assert!(update(&mut p, &[4], 62).0);
        // Without a PID list every tick takes a snapshot.
        for secs in 63..65 {
            let mut taken = false;
            let _ = p.update(None, Duration::from_secs(secs), || {
                taken = true;
                Ok(Vec::new())
            });
            assert!(taken);
        }
    }

    #[test]
    fn pause_restores_and_resume_applies_again() {
        let (mut engine, mut fake) = (Engine::new(rules(), TICK), Fake::default());
        run(&mut engine, &mut fake, 0..1);
        assert_eq!(engine.restore(false, &mut fake).len(), 1);
        // Already put back: a reload or "Restore all" must not write again.
        assert!(engine.restore(false, &mut fake).is_empty());
        run(&mut engine, &mut fake, 1..2);
        assert_eq!(fake.restores, [10]);
        assert_eq!(fake.applies, [10, 10]);
    }

    #[test]
    fn restore_all_leaves_the_instance_alone_until_it_restarts() {
        let (mut engine, mut fake) = (Engine::new(rules(), TICK), Fake::default());
        run(&mut engine, &mut fake, 0..1);
        engine.restore(true, &mut fake);
        fake.drift = Drift::Drifted;
        assert!(run(&mut engine, &mut fake, 1..20).is_empty());
        assert_eq!(fake.applies, [10]);
        engine.tick(&[], TICK * 20, &mut fake);
        run(&mut engine, &mut fake, 21..22);
        assert_eq!(fake.applies, [10, 10]);
    }

    #[test]
    fn a_gone_instance_is_not_restored() {
        let (mut engine, mut fake) = (Engine::new(rules(), TICK), Fake::default());
        run(&mut engine, &mut fake, 0..1);
        fake.created = 2;
        assert!(engine.restore(true, &mut fake).is_empty());
        assert!(engine.restore(true, &mut fake).is_empty());
        assert_eq!(fake.restores, [10]);
    }

    #[test]
    fn live_list_follows_the_instances() {
        let (mut engine, mut fake) = (Engine::new(rules(), TICK), Fake::default());
        run(&mut engine, &mut fake, 0..1);
        let live = engine.live();
        assert_eq!(live.len(), 1);
        assert_eq!(live[0].state, LiveState::Status(Outcome::Applied));
        engine.restore(true, &mut fake);
        assert_eq!(engine.live()[0].state, LiveState::Restored);
    }

    #[test]
    fn reload_restores_and_judges_again() {
        let (mut engine, mut fake) = (Engine::new(rules(), TICK), Fake::default());
        run(&mut engine, &mut fake, 0..1);
        let events = engine.reload(rules(), TICK, &mut fake);
        assert_eq!(events.len(), 1);
        run(&mut engine, &mut fake, 1..2);
        assert_eq!((fake.restores.len(), fake.applies.len()), (1, 2));
        engine.reload(RuleSet::default(), TICK, &mut fake);
        assert!(engine.is_idle() && engine.live().is_empty());
    }

    #[test]
    fn a_reused_pid_starts_over() {
        let (mut engine, mut fake) = (Engine::new(rules(), TICK), Fake::default());
        fake.outcome = Outcome::AccessDenied;
        run(&mut engine, &mut fake, 0..1);
        fake.created = 2;
        let events = run(&mut engine, &mut fake, 1..2);
        assert_eq!(events, [EventKind::Status(Outcome::IdentityMismatch)]);
        fake.outcome = Outcome::Applied;
        let events = run(&mut engine, &mut fake, 2..3);
        assert_eq!(events, [EventKind::Status(Outcome::Applied)]);
    }
}
