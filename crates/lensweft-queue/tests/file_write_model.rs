//! A model of creating one file, to test the design before any
//! code can write: durable intent, one use of each permission, Stop, crash and
//! recovery. It is a reference only. It touches no queue, no store and no disk,
//! and says nothing about how Windows or a real disk behaves.
//!
//! `explore` visits every order of the events below and checks each answer to the
//! user against the files of the model. Each broken rule in `Rule` must be found,
//! so the check itself is tested too. One of them is no rule of ours but an
//! assumption about the disk that is NOT proved: that a rename stays after a good
//! flush, also when the power goes. Without it "created" can become untrue.
use std::collections::{BTreeSet, HashSet};

/// A file under one of the two names, the final one or the temporary one.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
enum File {
    Ours { whole: bool },
    // Of another program. `same`: with the very bytes that we want to write.
    Foreign { same: bool },
}

const EMPTY: File = File::Ours { whole: false };
const WHOLE: File = File::Ours { whole: true };

/// What the store holds, each step committed before the next one begins.
#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
enum Record {
    Intent,
    StageSpent,
    StageBound,
    RenameSpent,
    /// The name was taken. The rename has ended and did nothing.
    RefusalSeen,
    /// The rename and the flush after it have ended well.
    PublishSeen,
    Closed(Answer),
}

/// What the user is told. All but `Attention` are statements about the file, at
/// the time of the answer: another program can change it afterwards.
#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
enum Answer {
    /// Nothing was made, not even a temporary file.
    Nothing,
    /// The file was not made. A temporary file may be left.
    NotPublished,
    NameTaken,
    Created,
    /// It is not known. Nothing is tried again.
    Attention,
}

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
enum Call {
    Create,
    Write,
    Rename,
    Flush,
}

/// What the worker hears about a call.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
enum Heard {
    Good,
    /// Certain: the name was taken and nothing was done.
    Taken,
    /// Any other error. It may have been done or not.
    Unclear,
}

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
enum Worker {
    SpendStage,
    Admit(Call),
    Wait(Call),
    BindStage,
    SpendRename,
    RecordRefusal,
    Settle,
    RecordPublish,
    Verify,
}

/// A rule left out on purpose.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Rule {
    None,
    StopIsNotAsked,
    OldEpochIsAdmitted,
    RenameBeforeItsRecord,
    AbsentMeansNotMade,
    SameBytesMeanOurs,
    AttentionIsTriedAgain,
    RestoredStoreIsTrusted,
    RenameReplaces,
    UnclearMeansNotMade,
    FailedFlushIsIgnored,
    GoodRenameIsNotVerified,
    VerifyLooksAtBytesOnly,
    /// The assumption about the disk, not a rule of the program.
    FlushKeepsTheName,
}

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
struct State {
    record: Record,
    /// The store was copied back from an earlier time.
    restored: bool,
    stage: Option<File>,
    target: Option<File>,
    /// Handed to the system. It can end late, also after Stop or a crash.
    running: Option<Call>,
    /// The result of the last call, if the worker still hears it.
    ended: Option<Heard>,
    worker: Option<Worker>,
    /// The worker belongs to the coordinator of now, not to an earlier one.
    current: bool,
    stopped: bool,
    // The rest limits the search or remembers what must not have happened.
    crashes: u8,
    renames: u8,
    creates: u8,
    late_admission: bool,
    /// The rename is safely on the disk, as assumed after a good flush.
    flushed: bool,
    /// Another program changed the final name, after the answer if it is `Created`.
    others: bool,
    /// Our rename took the place of a file of another program.
    replaced: bool,
}

const START: State = State {
    record: Record::Intent,
    restored: false,
    stage: None,
    target: None,
    running: None,
    ended: None,
    worker: Some(Worker::SpendStage),
    current: true,
    stopped: false,
    crashes: 0,
    renames: 0,
    creates: 0,
    late_admission: false,
    flushed: false,
    others: false,
    replaced: false,
};

/// What a new coordinator may conclude. It looks and never changes a file.
fn recover(state: &State, rule: Rule) -> Answer {
    if state.restored && rule != Rule::RestoredStoreIsTrusted {
        return Answer::Attention;
    }
    // Nothing that was handed over can still end.
    let quiet = state.running.is_none();
    let same = matches!(state.target, Some(WHOLE | File::Foreign { same: true }));
    match state.record {
        Record::Closed(answer) => answer,
        Record::Intent => Answer::Nothing,
        Record::StageSpent | Record::StageBound if quiet => Answer::NotPublished,
        Record::RefusalSeen if quiet && matches!(state.target, Some(File::Foreign { .. })) => {
            Answer::NameTaken
        }
        Record::RenameSpent if rule == Rule::AbsentMeansNotMade && state.target.is_none() => {
            Answer::NotPublished
        }
        Record::RenameSpent | Record::PublishSeen if rule == Rule::SameBytesMeanOurs && same => {
            Answer::Created
        }
        // The file may be there. After the handles are lost, its name and its
        // bytes do not prove that it is the one that was made.
        _ => Answer::Attention,
    }
}

impl State {
    fn close(mut self, answer: Answer) -> Self {
        self.record = Record::Closed(answer);
        self.worker = None;
        // Only what others do after the answer can excuse it.
        self.others &= answer != Answer::Created;
        self
    }

    fn at(mut self, worker: Worker) -> Self {
        self.worker = Some(worker);
        self
    }

    /// One step of the worker. None when it has to wait.
    fn work(mut self, rule: Rule) -> Option<Self> {
        let worker = self.worker?;
        // The store refuses every write of an earlier coordinator's worker.
        let stores = !matches!(worker, Worker::Admit(_) | Worker::Wait(_));
        if stores && !self.current {
            self.worker = None;
            return Some(self);
        }
        Some(match worker {
            Worker::SpendStage => {
                self.record = Record::StageSpent;
                self.at(Worker::Admit(Call::Create))
            }
            Worker::Admit(call) => return Some(self.admit(call, rule)),
            Worker::Wait(call) => {
                let heard = self.ended.take()?;
                match (call, heard) {
                    (Call::Create, Heard::Good) => self.at(Worker::Admit(Call::Write)),
                    (Call::Write, Heard::Good) => self.at(Worker::BindStage),
                    (Call::Rename, Heard::Good) => self.at(Worker::Admit(Call::Flush)),
                    (Call::Flush, Heard::Good) => self.at(Worker::RecordPublish),
                    (Call::Flush, _) if rule == Rule::FailedFlushIsIgnored => {
                        self.at(Worker::RecordPublish)
                    }
                    (Call::Rename, Heard::Taken) => self.at(Worker::RecordRefusal),
                    (_, _) if !self.current => {
                        self.worker = None;
                        self
                    }
                    (Call::Create | Call::Write, _) => self.close(Answer::NotPublished),
                    (Call::Rename, _) if rule == Rule::UnclearMeansNotMade => {
                        self.close(Answer::NotPublished)
                    }
                    (Call::Rename | Call::Flush, _) => self.close(Answer::Attention),
                }
            }
            Worker::BindStage => {
                self.record = Record::StageBound;
                self.at(match rule {
                    Rule::RenameBeforeItsRecord => Worker::Admit(Call::Rename),
                    _ => Worker::SpendRename,
                })
            }
            Worker::SpendRename => {
                self.record = Record::RenameSpent;
                self.at(Worker::Admit(Call::Rename))
            }
            Worker::RecordRefusal => {
                self.record = Record::RefusalSeen;
                self.at(Worker::Settle)
            }
            Worker::Settle => {
                let answer = recover(&self, rule);
                self.close(answer)
            }
            Worker::RecordPublish => {
                self.record = Record::PublishSeen;
                self.at(Worker::Verify)
            }
            // The handle is still held, so nobody could replace the file.
            Worker::Verify
                if self.target == Some(WHOLE) || rule == Rule::GoodRenameIsNotVerified =>
            {
                self.close(Answer::Created)
            }
            Worker::Verify
                if rule == Rule::VerifyLooksAtBytesOnly
                    && self.target == Some(File::Foreign { same: true }) =>
            {
                self.close(Answer::Created)
            }
            Worker::Verify => self.close(Answer::Attention),
        })
    }

    /// The one gate for every change of a file.
    fn admit(mut self, call: Call, rule: Rule) -> Self {
        let old = !self.current && rule != Rule::OldEpochIsAdmitted;
        let stopped = self.stopped && rule != Rule::StopIsNotAsked;
        if old {
            self.worker = None;
            return self;
        }
        if stopped {
            return self.close(match call {
                // The gate knows that this very call was not handed over.
                Call::Create | Call::Write | Call::Rename => Answer::NotPublished,
                Call::Flush => Answer::Attention,
            });
        }
        self.late_admission |= self.stopped || !self.current;
        self.creates += u8::from(call == Call::Create);
        self.renames += u8::from(call == Call::Rename);
        self.running = Some(call);
        self.at(Worker::Wait(call))
    }

    /// The ways in which the system can end the call.
    fn end(mut self, rule: Rule) -> Vec<Self> {
        let Some(call) = self.running.take() else {
            return Vec::new();
        };
        let mut done = self;
        let heard = match call {
            Call::Create if self.stage.is_some() => Heard::Taken,
            Call::Create => {
                done.stage = Some(EMPTY);
                Heard::Good
            }
            Call::Write => {
                done.stage = Some(WHOLE);
                Heard::Good
            }
            Call::Rename if self.target.is_some() && rule != Rule::RenameReplaces => Heard::Taken,
            Call::Rename => {
                done.replaced |= self.target.is_some();
                done.target = done.stage.take();
                Heard::Good
            }
            Call::Flush => {
                done.flushed = self.target == Some(WHOLE);
                Heard::Good
            }
        };
        let mut ways = vec![
            (done, heard),
            (self, Heard::Unclear),
            (done, Heard::Unclear),
        ];
        if call == Call::Rename {
            // Reported as good, but the file is not under the final name.
            ways.push((self, Heard::Good));
        }
        for (state, heard) in &mut ways {
            state.ended = state.worker.is_some().then_some(*heard);
        }
        ways.into_iter().map(|(state, _)| state).collect()
    }

    /// A call that was handed over and never happens: only its process is gone.
    fn drop_call(mut self) -> Option<Self> {
        (self.worker.is_none()).then(|| self.running.take())??;
        Some(self)
    }

    fn crash(mut self) -> Self {
        self.crashes += 1;
        self.worker = None;
        self.ended = None;
        self
    }

    /// The computer goes off. What was handed over is gone, and a rename that is
    /// not safely on the disk can be undone. That bytes can be lost is not modelled.
    fn reset(self, undo: bool, rule: Rule) -> Option<Self> {
        let mut state = self.crash();
        state.running = None;
        if undo {
            let safe = state.flushed && rule != Rule::FlushKeepsTheName;
            if safe || state.target != Some(WHOLE) || state.stage.is_some() {
                return None;
            }
            state.stage = state.target.take();
        }
        Some(state)
    }

    /// A new coordinator takes over. An old worker can still be there.
    fn take_over(mut self, rule: Rule) -> Self {
        self.crashes += 1;
        self.current = false;
        let answer = recover(&self, rule);
        self.record = Record::Closed(answer);
        self
    }

    fn next(self, rule: Rule) -> Vec<(&'static str, Self)> {
        let mut all = Vec::new();
        all.extend(self.work(rule).map(|state| ("work", state)));
        all.extend(self.end(rule).into_iter().map(|state| ("end", state)));
        all.extend(self.drop_call().map(|state| ("drop", state)));
        if !self.stopped {
            let mut state = self;
            state.stopped = true;
            all.push(("stop", state));
        }
        if self.crashes < 2 {
            all.push(("crash", self.crash()));
            all.extend(self.reset(false, rule).map(|state| ("reset", state)));
            all.extend(
                self.reset(true, rule)
                    .map(|state| ("reset and undo", state)),
            );
            all.push(("take over", self.take_over(rule)));
            if !self.restored && self.worker.is_none() {
                let mut state = self;
                (state.record, state.restored) = (Record::Intent, true);
                all.push(("restore", state));
            }
        }
        // Another program. While our handle is held it cannot take our file.
        let held = self.worker.is_some() || self.running.is_some();
        let free = matches!(self.target, Some(File::Foreign { .. }))
            || (self.target == Some(WHOLE) && !held);
        if free {
            let mut state = self;
            (state.target, state.others) = (None, true);
            all.push(("target removed", state));
        }
        for same in [false, true] {
            let file = Some(File::Foreign { same });
            if self.target.is_none() || (self.target == Some(WHOLE) && !held) {
                let mut state = self;
                state.target = file;
                state.others = true;
                all.push(("foreign target", state));
            }
            if self.stage.is_none() && self.creates == 0 {
                let mut state = self;
                state.stage = file;
                all.push(("foreign stage", state));
            }
        }
        // The same submission comes again.
        let asked = self.worker.is_none() && self.running.is_none();
        if asked && rule == Rule::AttentionIsTriedAgain {
            if let Record::Closed(Answer::Attention) = self.record {
                let mut state = self.at(Worker::SpendStage);
                state.current = true;
                all.push(("try again", state));
            }
        }
        all
    }

    /// What is wrong in this state, whatever comes later.
    fn fault(&self) -> Option<&'static str> {
        let ours = |file| matches!(file, Some(File::Ours { .. }));
        let answer = match self.record {
            Record::Closed(answer) => Some(answer),
            _ => None,
        };
        match answer {
            Some(Answer::Nothing) if ours(self.stage) || ours(self.target) => {
                Some("a file of ours is there after: nothing was made")
            }
            Some(Answer::NotPublished | Answer::NameTaken) if ours(self.target) => {
                Some("our file is there after: it was not made")
            }
            _ if self.target == Some(EMPTY) => Some("a part of a file has the final name"),
            _ if self.late_admission => Some("a call was admitted after Stop or a new epoch"),
            _ if self.renames > 1 || self.creates > 1 => Some("a permission was used twice"),
            _ if self.replaced => Some("a file of another program is gone"),
            Some(Answer::Created) if self.target != Some(WHOLE) && !self.others => {
                Some("our file is not there after: it was created")
            }
            _ => None,
        }
    }
}

struct Seen {
    states: usize,
    /// Each answer of a recovery, with the record that it found.
    recovered: BTreeSet<(Record, Answer)>,
    closed: BTreeSet<Answer>,
}

fn explore(rule: Rule) -> Result<Seen, (&'static str, Vec<&'static str>)> {
    let mut known = HashSet::from([START]);
    let mut open = vec![(START, vec![])];
    let mut seen = Seen {
        states: 0,
        recovered: BTreeSet::new(),
        closed: BTreeSet::new(),
    };
    while let Some((state, path)) = open.pop() {
        seen.states += 1;
        if let Record::Closed(answer) = state.record {
            seen.closed.insert(answer);
        }
        for (event, next) in state.next(rule) {
            let mut path = path.clone();
            path.push(event);
            if event == "take over" {
                let Record::Closed(answer) = next.record else {
                    unreachable!("a recovery always gives an answer")
                };
                assert_eq!((next.stage, next.target), (state.stage, state.target));
                if !state.restored {
                    seen.recovered.insert((state.record, answer));
                }
                if answer == Answer::Created
                    && state.record != Record::Closed(answer)
                    && state.target != Some(WHOLE)
                {
                    return Err(("the file of another program was called ours", path));
                }
            }
            if let (Record::Closed(before), Record::Closed(after)) = (state.record, next.record) {
                if before != after && !next.restored {
                    return Err(("an answer was changed", path));
                }
            }
            if let Some(fault) = next.fault() {
                return Err((fault, path));
            }
            if known.insert(next) {
                open.push((next, path));
            }
        }
    }
    Ok(seen)
}

#[test]
fn no_order_of_events_makes_an_answer_untrue() {
    let seen = explore(Rule::None).unwrap_or_else(|(fault, path)| panic!("{fault}: {path:?}"));
    assert!(seen.states > 500, "{}", seen.states);
    use Answer::*;
    assert_eq!(
        seen.closed,
        [Nothing, NotPublished, NameTaken, Created, Attention].into()
    );
    // The crash table of the design, in one place stricter: after the rename
    // and its flush were recorded, a recovery could be allowed to say "created"
    // if the file was guarded all the time. Here the guard is always lost.
    let table = seen
        .recovered
        .into_iter()
        .filter(|(record, _)| !matches!(record, Record::Closed(_)));
    assert_eq!(
        table.collect::<Vec<_>>(),
        [
            (Record::Intent, Nothing),
            (Record::StageSpent, NotPublished),
            (Record::StageSpent, Attention),
            (Record::StageBound, NotPublished),
            (Record::RenameSpent, Attention),
            (Record::RefusalSeen, NameTaken),
            (Record::RefusalSeen, Attention),
            (Record::PublishSeen, Attention),
        ]
    );
}

#[test]
fn every_rule_is_needed() {
    let late = "a call was admitted after Stop or a new epoch";
    let made = "our file is there after: it was not made";
    let gone = "our file is not there after: it was created";
    for (rule, expected) in [
        (Rule::StopIsNotAsked, late),
        (Rule::OldEpochIsAdmitted, late),
        (Rule::RenameBeforeItsRecord, made),
        (Rule::AbsentMeansNotMade, made),
        (
            Rule::SameBytesMeanOurs,
            "the file of another program was called ours",
        ),
        (Rule::AttentionIsTriedAgain, "a permission was used twice"),
        (
            Rule::RestoredStoreIsTrusted,
            "a file of ours is there after: nothing was made",
        ),
        (Rule::RenameReplaces, "a file of another program is gone"),
        (Rule::UnclearMeansNotMade, made),
        (Rule::FailedFlushIsIgnored, gone),
        (Rule::GoodRenameIsNotVerified, gone),
        (Rule::VerifyLooksAtBytesOnly, gone),
        (Rule::FlushKeepsTheName, gone),
    ] {
        let found = explore(rule).err().map(|(fault, _)| fault);
        assert_eq!(found, Some(expected), "{rule:?}");
    }
}

/// One request that came in. The same submission is never a second write.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct Request {
    submission: u8,
    digest: u8,
    folder: u8,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Reply {
    /// The only reply that lets a worker begin.
    Accepted,
    /// The state of the first one, without another write.
    Known(Record),
    Changed,
    FolderBusy,
    Quarantined,
}

fn submit(store: &mut Vec<(Request, Record)>, restored: bool, request: Request) -> Reply {
    if restored {
        return Reply::Quarantined;
    }
    let known = store
        .iter()
        .find(|(first, _)| first.submission == request.submission);
    if let Some((first, record)) = known {
        return if *first == request {
            Reply::Known(*record)
        } else {
            Reply::Changed
        };
    }
    // Two spellings of a name can be one file, so the whole folder waits.
    let settled =
        |record: &Record| matches!(record, Record::Closed(answer) if *answer != Answer::Attention);
    if store
        .iter()
        .any(|(other, record)| other.folder == request.folder && !settled(record))
    {
        return Reply::FolderBusy;
    }
    store.push((request, Record::Intent));
    Reply::Accepted
}

#[test]
fn a_submission_is_written_once_and_an_open_folder_waits() {
    let first = Request {
        submission: 1,
        digest: 1,
        folder: 1,
    };
    let records = [
        Record::Intent,
        Record::StageSpent,
        Record::StageBound,
        Record::RenameSpent,
        Record::RefusalSeen,
        Record::PublishSeen,
        Record::Closed(Answer::Attention),
        Record::Closed(Answer::Nothing),
        Record::Closed(Answer::NotPublished),
        Record::Closed(Answer::NameTaken),
        Record::Closed(Answer::Created),
    ];
    for (index, record) in records.into_iter().enumerate() {
        let mut store = Vec::new();
        assert_eq!(submit(&mut store, false, first), Reply::Accepted);
        store[0].1 = record;
        assert_eq!(submit(&mut store, false, first), Reply::Known(record));
        for changed in [
            Request { digest: 2, ..first },
            Request { folder: 2, ..first },
        ] {
            assert_eq!(submit(&mut store, false, changed), Reply::Changed);
        }
        let second = Request {
            submission: 2,
            ..first
        };
        let expected = if index < 7 {
            Reply::FolderBusy
        } else {
            Reply::Accepted
        };
        assert_eq!(submit(&mut store, true, second), Reply::Quarantined);
        assert_eq!(submit(&mut store, false, second), expected, "{record:?}");
        let elsewhere = Request {
            submission: 3,
            folder: 2,
            ..first
        };
        assert_eq!(submit(&mut store, false, elsewhere), Reply::Accepted);
    }
}
