//! Threads that run tools, one queue each. A thread belongs to one desktop for good (and can
//! only move before it makes a window or hook), so each hidden desktop gets a worker that moves
//! there first and then runs the tools for that desktop with a context of its own (its own UI
//! Automation client, element cache and started apps). Calls on one worker run in the order
//! they came (a desktop's posted input and its context need that); calls on two workers run at
//! once. A worker with no desktop runs on the process's own (the MCP server's lane for the
//! owner's desktop, the ghost apps and the AI session).

use crate::desktop::Desk;
use crate::tools::{self, Ctx, Lane, Res};
use crate::wait::{Cancel, Progress};
use serde_json::Value;
use std::collections::HashMap;
use std::sync::mpsc::{Sender, channel};
use std::sync::{Arc, Mutex};

/// A tool call for a worker, and what is done with its answer.
pub struct Job {
    pub name: String,
    pub args: Value,
    /// Where the call goes from this worker (its own desktop: [`Lane::Here`]).
    pub lane: Lane,
    pub cancel: Cancel,
    pub progress: Option<Progress>,
    /// Takes the answer (an error for a call cancelled before it started).
    pub reply: Box<dyn FnOnce(Res) + Send>,
}

/// What a worker's thread is given: a tool call, or something to do with its context (an MCP
/// server's end-of-session hook).
pub enum Msg {
    Job(Box<Job>),
    Run(Setup),
}

/// Something done with a worker's context on its thread.
pub type Setup = Box<dyn FnOnce(&mut Ctx) + Send>;

pub struct Worker {
    /// `None` once dropped: closing it is what ends the thread's loop.
    tx: Option<Sender<Msg>>,
    /// The thread says here that it has ended its apps and gone.
    done: Mutex<std::sync::mpsc::Receiver<()>>,
    /// The desktop it works on (None: the process's own).
    pub desk: Option<String>,
}

/// How long a server that is going waits for a desktop's thread to end the apps it started (a
/// thread stuck in a hung app's answer must not keep the server from exiting).
const END_WAIT: std::time::Duration = std::time::Duration::from_secs(3);

impl Drop for Worker {
    fn drop(&mut self) {
        self.tx = None;
        let done = self.done.lock().unwrap_or_else(|e| e.into_inner());
        let _ = done.recv_timeout(END_WAIT);
    }
}

/// What a panic said, for the answer.
pub(crate) fn panic_text(p: &(dyn std::any::Any + Send)) -> String {
    p.downcast_ref::<&str>()
        .map(|s| s.to_string())
        .or_else(|| p.downcast_ref::<String>().cloned())
        .unwrap_or_else(|| "a panic".into())
}

/// Run one job on a worker's context: as request work (its cancel and progress), a panic
/// caught and answered as an error (where the build unwinds) so the worker lives on.
fn run_job(ctx: &mut Ctx, job: Job) {
    if job.cancel.is_set() {
        // cancelled before it began: the tool is not run. The reply still gets the call (an MCP
        // server's answers nothing for a cancelled call, and forgets it)
        return (job.reply)(Res::err("cancelled before it started"));
    }
    ctx.cancel = job.cancel.clone();
    let (name, args, lane) = (job.name, job.args, job.lane);
    let r = crate::wait::as_job(&job.cancel, job.progress, || {
        std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            tools::run_lane(ctx, lane, &name, args)
        }))
    });
    let r = r.unwrap_or_else(|p| {
        // its UI Automation client may be half-way through something: a new one next time
        ctx.uia = None;
        Res::err(format!(
            "{name} failed inside {} ({}): a bug in it. Later calls work; try another way",
            crate::ext::brand().program,
            panic_text(&*p)
        ))
    });
    ctx.cancel = Cancel::default();
    (job.reply)(r);
}

impl Worker {
    /// Start the worker for `desk` (making the desktop if it isn't there), or with None one on
    /// the process's own desktop. `end_apps`: the apps its context started are ended as it goes
    /// (an MCP server's hidden desktop; never the command line's).
    pub fn spawn(desk: Option<&str>, cli: bool, end_apps: bool) -> Result<Worker, String> {
        Self::spawn_with(desk, cli, end_apps, None)
    }

    fn spawn_with(
        desk: Option<&str>,
        cli: bool,
        end_apps: bool,
        setup: Option<Setup>,
    ) -> Result<Worker, String> {
        let (tx, rx) = channel::<Msg>();
        let (ready_tx, ready_rx) = channel::<Result<(), String>>();
        let (done_tx, done) = channel::<()>();
        let name = desk.map(str::to_string);
        std::thread::Builder::new()
            .name(format!(
                "{}-{}",
                crate::ext::brand().program,
                desk.unwrap_or("own")
            ))
            .spawn(move || {
                use windows::Win32::System::Com::{COINIT_MULTITHREADED, CoInitializeEx};
                // SAFETY: COM for this thread, as the process's main thread has it.
                unsafe {
                    let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
                }
                let desk = match &name {
                    Some(n) => match Desk::create(n).and_then(|d| d.enter().map(|()| d)) {
                        Ok(d) => Some(d),
                        Err(e) => {
                            let _ = ready_tx.send(Err(e));
                            return;
                        }
                    },
                    None => None,
                };
                let _ = ready_tx.send(Ok(()));
                let mut ctx = Ctx::new(cli);
                ctx.desk = desk.as_ref().map(|d| d.name.clone());
                if let Some(s) = setup {
                    s(&mut ctx);
                }
                while let Ok(m) = rx.recv() {
                    match m {
                        Msg::Job(job) => run_job(&mut ctx, *job),
                        Msg::Run(f) => {
                            let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                                f(&mut ctx)
                            }));
                        }
                    }
                }
                // The server is going. Nobody can see an app on a hidden desktop, so the ones
                // this server started go with it (`launch keep=true` leaves one). The CLI is a
                // process per call: its apps stay until `apps action=stop`.
                if end_apps && !cli {
                    ctx.end_started();
                    // its pages in the shared browser too (its elements let go first: a held one
                    // keeps a closed window's process up)
                    ctx.refs.release();
                    ctx.uia = None;
                    crate::web::leave();
                }
                drop(ctx);
                drop(desk);
                let _ = done_tx.send(());
            })
            .map_err(|e| e.to_string())?;
        ready_rx
            .recv()
            .map_err(|_| "the desktop's thread ended before it started".to_string())??;
        Ok(Worker {
            tx: Some(tx),
            done: Mutex::new(done),
            desk: desk.map(str::to_string),
        })
    }

    /// A worker on the process's own desktop whose context is made by `setup` first (the MCP
    /// server's main lane: its pinned default and its shared desktops).
    pub fn spawn_own(cli: bool, setup: Setup) -> Result<Worker, String> {
        Self::spawn_with(None, cli, false, Some(setup))
    }

    /// Queue a job. Err(job): the thread has ended (it is handed back to try elsewhere).
    pub fn submit(&self, job: Job) -> Result<(), Box<Job>> {
        match &self.tx {
            Some(tx) => tx.send(Msg::Job(Box::new(job))).map_err(|e| match e.0 {
                Msg::Job(j) => j,
                Msg::Run(_) => unreachable!("a job was sent"),
            }),
            None => Err(Box::new(job)),
        }
    }

    /// Run `f` on this worker's context, in its queue, and wait up to `wait` for it. False:
    /// the thread has ended or it took longer.
    pub fn run(&self, f: Setup, wait: std::time::Duration) -> bool {
        let (done, rx) = channel::<()>();
        let f: Setup = Box::new(move |ctx| {
            f(ctx);
            let _ = done.send(());
        });
        self.tx
            .as_ref()
            .is_some_and(|tx| tx.send(Msg::Run(f)).is_ok())
            && rx.recv_timeout(wait).is_ok()
    }

    /// Run a tool here and wait for its answer.
    pub fn call(&self, name: &str, args: Value) -> Res {
        let (reply, rx) = channel();
        let job = Job {
            name: name.into(),
            args,
            lane: Lane::Here,
            cancel: Cancel::default(),
            progress: None,
            reply: Box::new(move |r| {
                let _ = reply.send(r);
            }),
        };
        let what = self.desk.clone().unwrap_or_else(|| "own".into());
        if self.submit(job).is_err() {
            return Res::err(format!("the {what} desktop stopped answering: try again"));
        }
        rx.recv()
            .unwrap_or_else(|_| Res::err(format!("{what} stopped while running that")))
    }
}

/// The workers of one program run (an MCP server, a command line), by lane: a hidden desktop's
/// name for its tools, `<name>#wait` for its waits (a long `wait_for` must not hold up an `act`
/// on the same desktop). A worker whose thread has ended is started again at its next call.
pub struct Desks {
    cli: bool,
    map: Mutex<HashMap<String, Arc<Worker>>>,
}

impl Desks {
    pub fn new(cli: bool) -> Desks {
        Desks {
            cli,
            map: Mutex::new(HashMap::new()),
        }
    }

    /// The worker of `key` on desktop `desk`, started when there is none.
    fn get(&self, key: &str, desk: &str) -> Result<Arc<Worker>, String> {
        let mut m = self.map.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(w) = m.get(key) {
            return Ok(w.clone());
        }
        let w = Arc::new(Worker::spawn(
            Some(desk),
            self.cli,
            !key.ends_with("#wait"),
        )?);
        m.insert(key.to_string(), w.clone());
        Ok(w)
    }

    /// Queue a job on `desk`'s worker (`wait`: its waits' worker), starting it if needed and
    /// once again if its thread has ended.
    /// When it can't be run, the job is answered with why.
    pub fn submit(&self, desk: &str, wait: bool, job: Job) {
        let key = if wait {
            format!("{desk}#wait")
        } else {
            desk.to_string()
        };
        let fail = |job: Job, why: String| (job.reply)(Res::err(why));
        let w = match self.get(&key, desk) {
            Ok(w) => w,
            Err(e) => return fail(job, e),
        };
        let Err(job) = w.submit(job) else { return };
        // its thread has ended (a panic the build could not catch): a new one
        self.map
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .remove(&key);
        match self.get(&key, desk) {
            Ok(w) => {
                if let Err(job) = w.submit(*job) {
                    fail(*job, format!("the {desk} desktop's thread ended twice"));
                }
            }
            Err(e) => fail(*job, e),
        }
    }

    /// Run a tool on `desk` and wait for its answer.
    pub fn call(&self, desk: &str, name: &str, args: Value) -> Res {
        let (reply, rx) = channel();
        let job = Job {
            name: name.into(),
            args,
            lane: Lane::Here,
            cancel: crate::wait::current_cancel().unwrap_or_default(),
            progress: None,
            reply: Box::new(move |r| {
                let _ = reply.send(r);
            }),
        };
        self.submit(desk, false, job);
        rx.recv()
            .unwrap_or_else(|_| Res::err(format!("{desk} stopped while running that")))
    }

    /// End every worker (each ends the apps its server started), waiting a little for each.
    pub fn close(&self) {
        let all: Vec<Arc<Worker>> = self
            .map
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .drain()
            .map(|(_, w)| w)
            .collect();
        drop(all);
    }
}

impl Drop for Desks {
    fn drop(&mut self) {
        self.close();
    }
}
