//! The generated users and their requests (ENG-7.2). The people of the lane `screen` ask the same
//! questions in both phases, each one after the answer to the one before. In the second phase many
//! assistants keep the lane `agents` full meanwhile, and one more person asks a hundred questions
//! at once in `screen` before the others start.

use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::Duration;

use accipiter_ports::{Clock as _, SystemClock};

use super::LoadError;
use super::exchange::{Call, text_at};
use super::issuer::{ASSISTANT, LocalIssuer};
use super::publication::question;
use super::replica::{PROCESSES, Replica};
use super::watch::{Seen, look};

/// The people who ask in both phases, and the questions of each.
const PEOPLE: u32 = 8;
const QUESTIONS: u32 = 12;
/// The assistants that keep the lane `agents` full.
const ASSISTANTS: u32 = 40;
/// The questions that one person asks at once.
const AT_ONCE: u32 = 100;

/// The first question of the person who asks many at once, and of the assistants: no two requests
/// of a phase ask the same.
const FIRST_AT_ONCE: u32 = 1_000;
const FIRST_OF_ASSISTANTS: u32 = 2_000;

/// The time between two looks at the lanes.
const LOOK: Duration = Duration::from_millis(25);

/// The looks at the lanes until the load must have filled them.
const LOOKS_TO_FILL: usize = 2_400;

/// A phase of the test.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Phase {
    /// The people of `screen` alone.
    Alone,
    /// The same people, with the assistants and the person who asks many questions at once.
    Loaded,
}

/// Who sent a request.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Sender {
    /// A person who asks in both phases, in `screen`.
    Person,
    /// The person who asks many questions at once, in `screen`.
    Hurried,
    /// An assistant, in `agents`.
    Assistant,
}

impl Sender {
    /// The lane of its requests (LIM-2.2).
    #[must_use]
    pub const fn lane(self) -> &'static str {
        match self {
            Self::Person | Self::Hurried => "screen",
            Self::Assistant => "agents",
        }
    }
}

/// A request that was answered.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Asked {
    /// Who sent it.
    pub sender: Sender,
    /// The time from its sending to its whole answer.
    pub took: Duration,
    /// The status code of the answer.
    pub status: u16,
    /// The code of the error, if the answer is one.
    pub code: Option<String>,
    /// The request identifier that the answer states.
    pub request_id: String,
    /// The signed receipt of the answer, if it has one.
    pub receipt: Option<String>,
}

/// What happened in a phase.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Happened {
    /// The requests, all answered.
    pub asked: Vec<Asked>,
    /// The lanes at each look while they ran.
    pub seen: Vec<Seen>,
}

/// The traffic to one replica.
pub struct Traffic<'a> {
    replica: &'a Replica,
    issuer: &'a LocalIssuer,
    operator: String,
}

impl<'a> Traffic<'a> {
    /// The traffic of the users of `issuer` to `replica`.
    #[must_use]
    pub fn new(replica: &'a Replica, issuer: &'a LocalIssuer) -> Self {
        let operator = replica.person(issuer, "operator", "accipiter:operate");
        Self {
            replica,
            issuer,
            operator,
        }
    }

    /// Runs `phase` until the people of `screen` have all their answers.
    ///
    /// # Errors
    ///
    /// [`LoadError`] when a request has no answer or the load does not fill the lanes.
    pub fn run(&self, phase: Phase) -> Result<Happened, LoadError> {
        let ended = AtomicBool::new(false);
        thread::scope(|scope| {
            let watching = scope.spawn(|| self.watch(&ended));
            let running = scope.spawn(|| {
                let asked = self.requests(phase, &ended);
                ended.store(true, Ordering::Release);
                asked
            });
            Ok(Happened {
                asked: joined(running)?,
                seen: joined(watching)?,
            })
        })
    }

    /// The lanes, looked at until `ended`.
    fn watch(&self, ended: &AtomicBool) -> Result<Vec<Seen>, LoadError> {
        let mut seen = Vec::new();
        while !ended.load(Ordering::Acquire) {
            seen.extend(look(self.replica, &self.operator)?);
            thread::sleep(LOOK);
        }
        Ok(seen)
    }

    /// The requests of `phase`. The assistants stop asking once every answer of `screen` came.
    fn requests(&self, phase: Phase, ended: &AtomicBool) -> Result<Vec<Asked>, LoadError> {
        if phase == Phase::Alone {
            return self.people();
        }
        thread::scope(|scope| {
            let assistants: Vec<_> = (0..ASSISTANTS)
                .map(|number| scope.spawn(move || self.assistant(number, ended)))
                .collect();
            let screen = self.loaded_screen();
            ended.store(true, Ordering::Release);
            let mut asked = screen?;
            for assistant in assistants {
                asked.extend(joined(assistant)?);
            }
            Ok(asked)
        })
    }

    /// The requests of `screen` once `agents` is full: those of the hurried person, and those of
    /// the others once most of the first wait.
    fn loaded_screen(&self) -> Result<Vec<Asked>, LoadError> {
        self.until(|lane| lane.lane == "agents" && lane.is_full())?;
        thread::scope(|scope| {
            let hurried = scope.spawn(|| self.hurried());
            self.until(|lane| lane.lane == "screen" && lane.queued >= u64::from(AT_ONCE / 2))?;
            let mut asked = self.people()?;
            asked.extend(joined(hurried)?);
            Ok(asked)
        })
    }

    /// Waits until a lane is as `wanted`.
    fn until(&self, wanted: impl Fn(&Seen) -> bool) -> Result<(), LoadError> {
        for _ in 0..LOOKS_TO_FILL {
            if look(self.replica, &self.operator)?.iter().any(&wanted) {
                return Ok(());
            }
            thread::sleep(LOOK);
        }
        Err(LoadError::new("load the lanes", "they never fill"))
    }

    /// The questions of the people of both phases.
    fn people(&self) -> Result<Vec<Asked>, LoadError> {
        thread::scope(|scope| {
            let people: Vec<_> = (0..PEOPLE)
                .map(|person| {
                    scope.spawn(move || {
                        let token = self.reader(&format!("person-{person}"));
                        let first = person * QUESTIONS;
                        (first..first + QUESTIONS)
                            .map(|number| self.ask(Sender::Person, &token, number))
                            .collect::<Result<Vec<_>, _>>()
                    })
                })
                .collect();
            let asked: Result<Vec<_>, _> = people.into_iter().map(joined).collect();
            Ok(asked?.concat())
        })
    }

    /// The questions of the hurried person, all at once.
    fn hurried(&self) -> Result<Vec<Asked>, LoadError> {
        let token = self.reader("hurried");
        let ask = |number| self.ask(Sender::Hurried, &token, FIRST_AT_ONCE + number);
        thread::scope(|scope| {
            let requests: Vec<_> = (0..AT_ONCE)
                .map(|number| scope.spawn(move || ask(number)))
                .collect();
            requests.into_iter().map(joined).collect()
        })
    }

    /// The questions of the assistant `number`, one after another until `ended`.
    fn assistant(&self, number: u32, ended: &AtomicBool) -> Result<Vec<Asked>, LoadError> {
        let subject = format!("assisted-{number}");
        let resource = self.replica.resource();
        let token = self
            .issuer
            .token(&resource, &subject, ASSISTANT, "accipiter:query");
        let mut asked = Vec::new();
        let mut next = FIRST_OF_ASSISTANTS + number;
        while !ended.load(Ordering::Acquire) {
            asked.push(self.ask(Sender::Assistant, &token, next)?);
            next += ASSISTANTS;
        }
        Ok(asked)
    }

    fn reader(&self, subject: &str) -> String {
        self.replica.person(self.issuer, subject, "accipiter:query")
    }

    /// The question `number` of `sender`, answered.
    fn ask(&self, sender: Sender, token: &str, number: u32) -> Result<Asked, LoadError> {
        let clock = SystemClock::new();
        let body = question(number);
        let sent = clock.now_monotonic();
        let answer = self.replica.send(&Call {
            method: "POST",
            path: "/v1/query",
            token,
            body: Some(&body),
        })?;
        let took = clock.now_monotonic().duration_since(sent);
        let id = answer.header("accipiter-request-id").unwrap_or_default();
        Ok(Asked {
            sender,
            took,
            status: answer.status,
            code: answer.code(),
            request_id: id.to_owned(),
            receipt: text_at(&answer.json(), "/receipt").map(str::to_owned),
        })
    }
}

/// The most turns that requests already running, or answered out of the order of their turns, add
/// to what LIM-5.3 lets a user wait: one for each process at the start of the wait, and one at its
/// end.
pub const TURNS_OF_PROCESSES: u64 = 2 * PROCESSES;

/// What the thread `handle` returned; one that panicked is an error of the test.
fn joined<T>(handle: thread::ScopedJoinHandle<'_, Result<T, LoadError>>) -> Result<T, LoadError> {
    handle
        .join()
        .unwrap_or_else(|_| Err(LoadError::new("send the requests", "a thread panicked")))
}
