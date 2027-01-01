//! What the compositor needs LaunchServices for, which it cannot call from outside Darling: telling it which app is in front, and
//! asking it what kind of app a process is.
//!
//! The calls can wait for `launchservicesd`, so they are made on a thread of their own and never hold up a Mach message. What is
//! asked for comes on the control socket only, which keeps it in the order the compositor sent it. If several front app reports
//! wait when the thread gets to them, only the newest still says who is in front: LaunchServices is told of that one. Every
//! report is answered.
//!
//! No request for an app's type is dropped, and each is answered with the type if LaunchServices has one. LaunchServices says
//! when the type of some app changes, but not which one it is, so the relay then looks at all that it was asked about, and sends
//! the types that changed. It looks with each front app report too: at the app in front before it answers, and at the others
//! after that, which is all that is left if LaunchServices can't be asked to say it.
//!
//! A dormant app gets its type back before LaunchServices is told that it is in front, which refuses a background-only one.

use std::io;
use std::iter::once;
use std::sync::Arc;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::thread;
use std::time::Instant;

use ahash::AHashMap;
use sugarplum_ipc::ClientMessage;
use sugarplum_ipc::mach::FrontAppOutcome;
use sugarplum_models::{AppType, ApplicationInformationSeed, ProcessSerialNumber, ReturnCode, Seq};
use sugarplum_sys::launch_services::{self, Error};

use super::{Inner, Origin, Socket};

/// The calls to LaunchServices that the relay makes, one at a time and on one thread: [`SystemLaunchServices`], except in tests.
pub trait LaunchServices: Send {
    /// Say that an app is in front ([`launch_services::set_front_application`]).
    ///
    /// # Errors
    ///
    /// If LaunchServices cannot be called.
    fn set_front_application(&mut self, psn: ProcessSerialNumber) -> Result<ReturnCode, Error>;

    /// What kind of app it is, or `None` if there is no such app ([`launch_services::application_type`]).
    ///
    /// # Errors
    ///
    /// If LaunchServices cannot be called or gives an unknown type.
    fn application_type(&mut self, psn: ProcessSerialNumber) -> Result<Option<AppType>, Error>;

    /// The number that changes with what LaunchServices knows of the app
    /// ([`launch_services::application_information_seed`]).
    ///
    /// # Errors
    ///
    /// If LaunchServices cannot be called.
    fn application_information_seed(
        &mut self,
        psn: ProcessSerialNumber,
    ) -> Result<Option<ApplicationInformationSeed>, Error>;

    /// Give a dormant app its type back ([`launch_services::restore_application_type`]). Returns whether it had one.
    ///
    /// # Errors
    ///
    /// If LaunchServices cannot be called or refuses.
    fn restore_application_type(&mut self, psn: ProcessSerialNumber) -> Result<bool, Error>;

    /// Have `changed` called when the type of any app changes ([`launch_services::watch_application_types`]).
    ///
    /// # Errors
    ///
    /// If LaunchServices cannot be called or refuses.
    fn watch_application_types(
        &mut self,
        changed: Box<dyn Fn() + Send + Sync>,
    ) -> Result<(), Error>;
}

/// The LaunchServices of the system.
#[derive(Clone, Copy, Debug)]
pub struct SystemLaunchServices;

impl LaunchServices for SystemLaunchServices {
    fn set_front_application(&mut self, psn: ProcessSerialNumber) -> Result<ReturnCode, Error> {
        launch_services::set_front_application(psn)
    }

    fn application_type(&mut self, psn: ProcessSerialNumber) -> Result<Option<AppType>, Error> {
        launch_services::application_type(psn)
    }

    fn application_information_seed(
        &mut self,
        psn: ProcessSerialNumber,
    ) -> Result<Option<ApplicationInformationSeed>, Error> {
        launch_services::application_information_seed(psn)
    }

    fn restore_application_type(&mut self, psn: ProcessSerialNumber) -> Result<bool, Error> {
        launch_services::restore_application_type(psn)
    }

    fn watch_application_types(
        &mut self,
        changed: Box<dyn Fn() + Send + Sync>,
    ) -> Result<(), Error> {
        launch_services::watch_application_types(changed)
    }
}

/// What the thread has to do.
pub(super) enum Job {
    /// The compositor reports the front app.
    FrontApp(FrontAppReport),
    /// The compositor asks for a type.
    AppType(AppTypeRequest),
    /// LaunchServices says that some type changed.
    TypesChanged,
}

/// One report from the compositor.
pub(super) struct FrontAppReport {
    psn: ProcessSerialNumber,
    token: Seq,
    /// Where the answer goes.
    socket: Arc<Socket>,
}

impl FrontAppReport {
    /// Answer the report. A socket that is gone is noticed by its reader.
    fn answer(&self, outcome: FrontAppOutcome) {
        let message = ClientMessage::MachFrontAppReported {
            token: self.token,
            outcome,
        };
        if let Err(error) = self.socket.send(&message) {
            tracing::warn!(%error, token = %self.token, "could not answer a front app report");
        }
    }
}

/// The compositor wants to know the type of an app.
pub(super) struct AppTypeRequest {
    psn: ProcessSerialNumber,
    /// Where the type goes.
    socket: Arc<Socket>,
}

/// An app whose type the compositor wants to know.
struct KnownApp {
    /// Where its type goes.
    socket: Arc<Socket>,
    /// LaunchServices' number for what it knew of the app when the type was last looked up, if it had one.
    seed: Option<ApplicationInformationSeed>,
    /// The type that was sent last.
    sent: Option<AppType>,
}

/// What a look at an app found.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Found {
    /// Its type, which the compositor has now.
    Type,
    /// LaunchServices does not have the app.
    Nothing,
    /// The compositor is gone.
    NoCompositor,
}

impl KnownApp {
    const fn new(socket: Arc<Socket>) -> Self {
        Self {
            socket,
            seed: None,
            sent: None,
        }
    }

    /// Look the type up if anything about the app changed, and send it if it is not the one that was sent last. If the compositor
    /// `asked` for it, do both in any case.
    fn look(
        &mut self,
        psn: ProcessSerialNumber,
        services: &mut dyn LaunchServices,
        asked: bool,
    ) -> Result<Found, Error> {
        // The seed comes first, as in SkyLight: a change between the two calls is then found the next time.
        let seed = services.application_information_seed(psn)?;
        if !asked && seed.is_some() && seed == self.seed {
            return Ok(Found::Type);
        }
        let Some(app_type) = services.application_type(psn)? else {
            (self.seed, self.sent) = (None, None);
            return Ok(Found::Nothing);
        };
        let is_new = self.sent != Some(app_type);
        if is_new || asked {
            let message = ClientMessage::MachAppTypeReported { psn, app_type };
            if let Err(error) = self.socket.send(&message) {
                tracing::warn!(%psn, %error, "could not report the type of an app");
                return Ok(Found::NoCompositor);
            }
            if is_new {
                tracing::info!(%psn, ?app_type, before = ?self.sent, "reported the type of an app");
            } else {
                tracing::debug!(%psn, ?app_type, "reported the type of an app again");
            }
            self.sent = Some(app_type);
        }
        self.seed = seed;
        Ok(Found::Type)
    }
}

/// What the thread that makes the calls has.
struct Caller {
    services: Box<dyn LaunchServices>,
    /// The apps to look at again. One that is not here any more is back with its next front app report.
    known: AHashMap<ProcessSerialNumber, KnownApp>,
    /// Whether a type that could not be looked up was logged as a warning.
    warned: bool,
    /// Where LaunchServices says that a type changed, until it is asked to.
    notify: Option<Sender<Job>>,
}

impl Caller {
    /// Ask LaunchServices to say when a type changes, which it then does for good. It is asked with the first job, and not at the
    /// start, because the relay starts before `launchservicesd`.
    fn watch_types(&mut self) {
        let Some(jobs) = self.notify.take() else {
            return;
        };
        // A thread that is gone needs no types.
        let changed = Box::new(move || drop(jobs.send(Job::TypesChanged)));
        match self.services.watch_application_types(changed) {
            Ok(()) => tracing::info!("LaunchServices says when the type of an app changes"),
            Err(error) => {
                tracing::warn!(%error, "LaunchServices does not say when the type of an app changes: the relay looks at each front app report");
            }
        }
    }

    /// Give the app that is now in front its type back, if it is dormant. It is not said before that it is: the compositor would
    /// take it for an app that became dormant in front.
    fn wake(&mut self, psn: ProcessSerialNumber) -> Result<(), Error> {
        if let Some(app) = self.known.get(&psn)
            && app.sent != Some(AppType::Dormant)
            && app.seed.is_some()
            && self.services.application_information_seed(psn)? == app.seed
        {
            return Ok(());
        }
        if self.services.restore_application_type(psn)? {
            tracing::info!(%psn, "gave a dormant app its type back");
        }
        Ok(())
    }

    /// Tell LaunchServices of the front app, answer the report, and look for types that changed. That of the front app goes before
    /// the answer, because the app handles its activation after that.
    fn report_front_app(&mut self, report: &FrontAppReport) {
        let &FrontAppReport { psn, token, .. } = report;
        if let Err(error) = self.wake(psn) {
            tracing::warn!(%psn, %error, "could not give an app in front its type back");
        }
        let started = Instant::now();
        let result = self.services.set_front_application(psn);
        let took = started.elapsed();
        let outcome = match result {
            Ok(status) => {
                if status == ReturnCode::SUCCESS {
                    tracing::info!(%psn, %token, ?took, "reported front app");
                } else {
                    tracing::warn!(%psn, %token, status = status.0, ?took, "LaunchServices refused a front app report");
                }
                FrontAppOutcome::Told(status)
            }
            Err(error) => {
                tracing::warn!(%psn, %token, %error, "LaunchServices could not be told of the front app");
                FrontAppOutcome::Unavailable
            }
        };
        let known = self.known.remove(&psn);
        let app = known.unwrap_or_else(|| KnownApp::new(report.socket.clone()));
        self.look(psn, app, false);
        report.answer(outcome);
        self.correct(psn);
        self.look_at_all();
    }

    /// Say once more that an app is dormant, if it still is. The compositor takes one that comes to the front for a regular app
    /// until the report of it is answered, which is wrong if it did not get its type back.
    fn correct(&mut self, psn: ProcessSerialNumber) {
        if self
            .known
            .get(&psn)
            .is_some_and(|app| app.sent == Some(AppType::Dormant))
            && let Some(app) = self.known.remove(&psn)
        {
            self.look(psn, app, true);
        }
    }

    /// Look for types that changed.
    fn look_at_all(&mut self) {
        for (psn, app) in std::mem::take(&mut self.known) {
            self.look(psn, app, false);
        }
    }

    /// Answer a request for the type of an app.
    fn answer_type_request(&mut self, AppTypeRequest { psn, socket }: AppTypeRequest) {
        // What was sent on another socket says nothing about what this compositor knows.
        let known = self.known.remove(&psn);
        let known = known.filter(|app| Arc::ptr_eq(&app.socket, &socket));
        let app = known.unwrap_or_else(|| KnownApp::new(socket));
        self.look(psn, app, true);
    }

    /// Look at an app, and keep it to look at again if LaunchServices has it. If the compositor `asked` for it, one that
    /// LaunchServices does not have yet gets a second look too.
    fn look(&mut self, psn: ProcessSerialNumber, mut app: KnownApp, asked: bool) {
        let keep = match app.look(psn, &mut *self.services, asked) {
            Ok(found) => found == Found::Type || (asked && found == Found::Nothing),
            Err(error) if self.warned => {
                tracing::debug!(%psn, %error, "could not look up the type of an app");
                false
            }
            Err(error) => {
                self.warned = true;
                tracing::warn!(%psn, %error, "could not look up the type of an app; this is said once");
                false
            }
        };
        if keep {
            self.known.insert(psn, app);
        } else {
            tracing::debug!(%psn, "the app is not looked at again before its next front app report");
        }
    }
}

/// Start the thread that makes the calls. It ends when the returned sender is dropped, and the function that `services` was
/// given to call.
pub(super) fn start(services: Box<dyn LaunchServices>) -> io::Result<Sender<Job>> {
    let (sender, jobs): (_, Receiver<Job>) = channel();
    let mut caller = Caller {
        services,
        known: AHashMap::default(),
        warned: false,
        notify: Some(sender.clone()),
    };
    thread::Builder::new()
        .name("sugarplum-relay-launch-services".to_owned())
        .spawn(move || {
            while let Ok(first) = jobs.recv() {
                caller.watch_types();
                let mut newest: Option<FrontAppReport> = None;
                let mut requests = Vec::new();
                let mut superseded = Vec::new();
                let mut changed = false;
                for job in once(first).chain(jobs.try_iter()) {
                    match job {
                        Job::FrontApp(newer) => {
                            if let Some(older) = newest.replace(newer) {
                                tracing::debug!(psn = %older.psn, token = %older.token, "front app report superseded");
                                older.answer(FrontAppOutcome::Superseded);
                                superseded.push(older.psn);
                            }
                        }
                        Job::AppType(request) => requests.push(request),
                        Job::TypesChanged => changed = true,
                    }
                }
                // An app's activation waits for the answer to a report, so that goes first. It looks at all types too.
                if let Some(report) = newest {
                    caller.report_front_app(&report);
                } else if changed {
                    caller.look_at_all();
                }
                for psn in superseded {
                    caller.correct(psn);
                }
                for request in requests {
                    caller.answer_type_request(request);
                }
            }
        })?;
    Ok(sender)
}

impl Inner {
    /// The compositor reports the front app: leave it to the thread. On a connection's socket it is refused.
    pub(super) fn report_front_app(
        &self,
        origin: Origin,
        socket: &Arc<Socket>,
        psn: ProcessSerialNumber,
        token: Seq,
    ) {
        if origin != Origin::Control {
            self.warn_once(origin, "a front app report on a connection's socket", &psn);
            return;
        }
        let report = FrontAppReport {
            psn,
            token,
            socket: socket.clone(),
        };
        if let Err(unsent) = self.launch_services.send(Job::FrontApp(report)) {
            tracing::error!(%psn, "the thread that reports the front app is gone");
            if let Job::FrontApp(report) = unsent.0 {
                report.answer(FrontAppOutcome::Unavailable);
            }
        }
    }

    /// The compositor asks for the type of an app: leave it to the thread. On a connection's socket it is refused.
    pub(super) fn request_app_type(
        &self,
        origin: Origin,
        socket: &Arc<Socket>,
        psn: ProcessSerialNumber,
    ) {
        if origin != Origin::Control {
            self.warn_once(origin, "an app type request on a connection's socket", &psn);
            return;
        }
        let socket = socket.clone();
        let request = Job::AppType(AppTypeRequest { psn, socket });
        if self.launch_services.send(request).is_err() {
            tracing::error!(%psn, "the thread that looks up the types of apps is gone");
        }
    }
}
