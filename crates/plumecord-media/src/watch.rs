use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread;
use std::time::{Duration, Instant, SystemTime};

use windows::Foundation::TypedEventHandler;
use windows::Graphics::Imaging::{
    BitmapAlphaMode, BitmapDecoder, BitmapEncoder, BitmapPixelFormat,
};
use windows::Media::Control::{
    GlobalSystemMediaTransportControlsSession as Session,
    GlobalSystemMediaTransportControlsSessionManager as Manager,
    GlobalSystemMediaTransportControlsSessionMediaProperties as Properties,
    GlobalSystemMediaTransportControlsSessionPlaybackStatus as PlaybackStatus,
};
use windows::Media::{MediaPlaybackAutoRepeatMode as Repeats, MediaPlaybackType as Played};
use windows::Storage::Streams::{
    Buffer, DataReader, IRandomAccessStream, InMemoryRandomAccessStream, InputStreamOptions,
};
use windows::core::{Error, HRESULT, HSTRING, Interface, Result, RuntimeType};
use windows_future::{IAsyncAction, IAsyncOperation, IAsyncOperationWithProgress};

use crate::{
    Clock, Host, Kind, Modes, Offers, Player, PlayerId, Press, Repeat, Report, Snapshot, Song,
    Source, Wish,
};

const PATIENCE: Duration = Duration::from_secs(2);
const SETTLE: Duration = Duration::from_millis(60);
const LONGEST: Duration = Duration::from_millis(300);
const STUCK: Duration = Duration::from_secs(30);
const LATE: Duration = Duration::from_millis(1);
const LINGER: Duration = Duration::from_millis(1_500);
const LOOK_AGAIN: Duration = Duration::from_secs(60);
const SLEPT: Duration = Duration::from_secs(5);
const LOOK_AGAIN_QUIET: Duration = Duration::from_secs(300);
const PAUSES: [Duration; 3] = [
    Duration::from_secs(2),
    Duration::from_secs(10),
    Duration::from_secs(60),
];
const MOST_PLAYERS: usize = 16;
const MAX_COVER: u64 = 8 << 20;
const WIDEST_COVER: u32 = 4_096;
const DRAWN_AS_IS: [&[u8]; 4] = [b"\x89PNG", b"\xff\xd8\xff", b"GIF8", b"RIFF"];
const MAX_TEXT: usize = 300;
const TIMED_OUT: HRESULT = HRESULT(0x8007_05B4_u32.cast_signed());
const NOT_REGISTERED: HRESULT = HRESULT(0x8004_0154_u32.cast_signed());
const UNIX_EPOCH_TICKS: i64 = 116_444_736_000_000_000;
const TICK_NANOS: u64 = 100;

static SONGS: AtomicU64 = AtomicU64::new(1);

enum Heard<A> {
    Players,
    Song(PlayerId),
    State(PlayerId),
    Wish(Wish),
    Ask(A),
    Stop,
}

pub struct Watch<A> {
    tell: Sender<Heard<A>>,
    snapshot: Arc<Mutex<Arc<Snapshot>>>,
}

impl<A: Send + 'static> Watch<A> {
    /// # Errors
    /// When Windows gives no thread.
    pub fn start<H: Host<Ask = A>>(
        host: impl FnOnce() -> H + Send + 'static,
        browsers: bool,
    ) -> std::io::Result<Self> {
        let (tell, heard) = mpsc::channel();
        let snapshot = Arc::new(Mutex::new(Arc::default()));
        let mut run = Run {
            tell: tell.clone(),
            snapshot: Arc::clone(&snapshot),
            known: Vec::new(),
            count: 0,
            pick: None,
            shown: None,
            browsers,
            lingers: None,
            looked: Instant::now(),
        };
        thread::Builder::new()
            .name("plumecord-media".to_owned())
            .spawn(move || run.all(&mut host(), &heard))?;
        Ok(Self { tell, snapshot })
    }

    #[must_use]
    pub fn snapshot(&self) -> Arc<Snapshot> {
        Arc::clone(&self.snapshot.lock().unwrap_or_else(PoisonError::into_inner))
    }

    pub fn wish(&self, wish: Wish) {
        let _ = self.tell.send(Heard::Wish(wish));
    }

    pub fn ask(&self, ask: A) {
        let _ = self.tell.send(Heard::Ask(ask));
    }
}

impl<A> Drop for Watch<A> {
    fn drop(&mut self) {
        let _ = self.tell.send(Heard::Stop);
    }
}

fn finished<T>(
    done: &Receiver<()>,
    result: impl FnOnce() -> Result<T>,
    cancel: impl FnOnce() -> Result<()>,
) -> Result<T> {
    if done.recv_timeout(PATIENCE).is_ok() {
        return result();
    }
    let _ = cancel();
    Err(Error::from_hresult(TIMED_OUT))
}

fn wait<T: RuntimeType + 'static>(asked: &IAsyncOperation<T>) -> Result<T> {
    let (tell, done) = mpsc::channel();
    asked.when(move |_| {
        let _ = tell.send(());
    })?;
    finished(&done, || asked.GetResults(), || asked.Cancel())
}

fn wait_read<T: RuntimeType + 'static>(asked: &IAsyncOperationWithProgress<T, u32>) -> Result<T> {
    let (tell, done) = mpsc::channel();
    asked.when(move |_| {
        let _ = tell.send(());
    })?;
    finished(&done, || asked.GetResults(), || asked.Cancel())
}

fn wait_action(asked: &IAsyncAction) -> Result<()> {
    let (tell, done) = mpsc::channel();
    asked.when(move |_| {
        let _ = tell.send(());
    })?;
    finished(&done, || asked.GetResults(), || asked.Cancel())
}

struct Handlers {
    session: Session,
    song: Option<i64>,
    playback: Option<i64>,
    timeline: Option<i64>,
}

impl Handlers {
    fn hear<A: Send + 'static>(session: Session, id: PlayerId, tell: &Sender<Heard<A>>) -> Self {
        macro_rules! tells {
            ($what:expr) => {{
                let tell = tell.clone();
                TypedEventHandler::new(move |_, _| {
                    let _ = tell.send($what);
                    Ok(())
                })
            }};
        }
        Self {
            song: session
                .MediaPropertiesChanged(&tells!(Heard::Song(id)))
                .ok(),
            playback: session.PlaybackInfoChanged(&tells!(Heard::State(id))).ok(),
            timeline: session
                .TimelinePropertiesChanged(&tells!(Heard::State(id)))
                .ok(),
            session,
        }
    }
}

impl Drop for Handlers {
    fn drop(&mut self) {
        if let Some(token) = self.song {
            let _ = self.session.RemoveMediaPropertiesChanged(token);
        }
        if let Some(token) = self.playback {
            let _ = self.session.RemovePlaybackInfoChanged(token);
        }
        if let Some(token) = self.timeline {
            let _ = self.session.RemoveTimelinePropertiesChanged(token);
        }
    }
}

struct Listening {
    manager: Manager,
    current: Option<i64>,
    sessions: Option<i64>,
}

impl Listening {
    fn start<A: Send + 'static>(tell: &Sender<Heard<A>>) -> Result<Self> {
        let manager = wait(&Manager::RequestAsync()?)?;
        let (current, sessions) = (tell.clone(), tell.clone());
        Ok(Self {
            current: manager
                .CurrentSessionChanged(&TypedEventHandler::new(move |_, _| {
                    let _ = current.send(Heard::Players);
                    Ok(())
                }))
                .ok(),
            sessions: manager
                .SessionsChanged(&TypedEventHandler::new(move |_, _| {
                    let _ = sessions.send(Heard::Players);
                    Ok(())
                }))
                .ok(),
            manager,
        })
    }

    fn front(&self) -> Option<HSTRING> {
        self.manager
            .GetCurrentSession()
            .and_then(|session| session.SourceAppUserModelId())
            .ok()
    }
}

impl Drop for Listening {
    fn drop(&mut self) {
        if let Some(token) = self.current {
            let _ = self.manager.RemoveCurrentSessionChanged(token);
        }
        if let Some(token) = self.sessions {
            let _ = self.manager.RemoveSessionsChanged(token);
        }
    }
}

struct Known {
    id: PlayerId,
    key: HSTRING,
    nth: usize,
    source: Source,
    handlers: Handlers,
    song: Song,
    clock: Clock,
    offers: Offers,
    modes: Modes,
    song_due: bool,
    state_due: bool,
    cover_due: bool,
    stuck: Option<Instant>,
}

impl Known {
    const fn session(&self) -> &Session {
        &self.handlers.session
    }

    fn is_stuck(&self) -> bool {
        self.stuck.is_some_and(|since| since.elapsed() < STUCK)
    }

    fn player(&self) -> Player {
        Player {
            id: self.id,
            key: self.key.to_string_lossy().into(),
            app: self.source.name.clone(),
            kind: self.source.kind,
            song: self.song.clone(),
            clock: self.clock,
            offers: self.offers,
            modes: self.modes,
        }
    }
}

struct Run<A> {
    tell: Sender<Heard<A>>,
    snapshot: Arc<Mutex<Arc<Snapshot>>>,
    known: Vec<Known>,
    count: u32,
    pick: Option<PlayerId>,
    shown: Option<PlayerId>,
    browsers: bool,
    lingers: Option<(Player, Instant)>,
    looked: Instant,
}

impl<A: Send + 'static> Run<A> {
    fn all<H: Host<Ask = A>>(&mut self, host: &mut H, heard: &Receiver<Heard<A>>) {
        let mut tries = 0;
        loop {
            let began = Instant::now();
            let Err(err) = self.follow(host, heard) else {
                return;
            };
            self.known.clear();
            self.publish(host, Snapshot::default());
            if began.elapsed() > LOOK_AGAIN {
                tries = 0;
            }
            let pause = PAUSES.get(tries).filter(|_| err.code() != NOT_REGISTERED);
            if pause.is_none() {
                host.failed(&err.code().to_string());
            }
            tries += 1;
            let until = pause.map(|pause| Instant::now() + *pause);
            loop {
                let left = until.map(|until| until.saturating_duration_since(Instant::now()));
                let next = left.into_iter().chain(host.wait()).min().map_or_else(
                    || heard.recv().map_err(|_| RecvTimeoutError::Disconnected),
                    |left| heard.recv_timeout(left),
                );
                match next {
                    Ok(Heard::Stop) | Err(RecvTimeoutError::Disconnected) => return,
                    Err(RecvTimeoutError::Timeout)
                        if until.is_some_and(|until| until <= Instant::now()) =>
                    {
                        break;
                    }
                    Err(RecvTimeoutError::Timeout) => {
                        if host.wait().is_some_and(|wait| wait.is_zero()) {
                            host.woke();
                        }
                    }
                    Ok(Heard::Ask(ask)) => host.asked(ask),
                    Ok(Heard::Wish(Wish::Browsers(on))) => self.browsers = on,
                    Ok(_) => {}
                }
            }
        }
    }

    fn follow<H: Host<Ask = A>>(&mut self, host: &mut H, heard: &Receiver<Heard<A>>) -> Result<()> {
        let listening = Listening::start(&self.tell)?;
        self.list(&listening, host)?;
        loop {
            self.read(&listening, host);
            let (since, pause) = (Instant::now(), self.pause(host));
            let next = match heard.recv_timeout(pause) {
                Ok(first) => Some(first),
                Err(RecvTimeoutError::Disconnected) => return Ok(()),
                Err(RecvTimeoutError::Timeout) => None,
            };
            let gap = since.elapsed().saturating_sub(pause);
            if gap > SLEPT {
                for known in &mut self.known {
                    known.clock = known.clock.slept(gap);
                }
                self.list(&listening, host)?;
            }
            let Some(mut next) = next else {
                if host.wait().is_some_and(|wait| wait.is_zero()) {
                    host.woke();
                }
                self.look_again(&listening, host)?;
                continue;
            };
            let settled = Instant::now() + LONGEST;
            loop {
                match next {
                    Heard::Stop => return Ok(()),
                    Heard::Players => self.list(&listening, host)?,
                    Heard::Song(id) => {
                        self.due(id, |known| {
                            known.song_due = true;
                            known.state_due = true;
                        });
                    }
                    Heard::State(id) => self.due(id, |known| known.state_due = true),
                    Heard::Wish(wish) => {
                        self.read(&listening, host);
                        self.wish(wish, &listening, host);
                        break;
                    }
                    Heard::Ask(ask) => {
                        host.asked(ask);
                        break;
                    }
                }
                let left = settled.saturating_duration_since(Instant::now());
                match heard.recv_timeout(SETTLE.min(left)) {
                    Ok(more) => next = more,
                    Err(_) => break,
                }
            }
        }
    }

    fn pause<H: Host<Ask = A>>(&self, host: &mut H) -> Duration {
        let now = Instant::now();
        let doubt = self.known.iter().filter_map(|known| known.clock.doubt(now));
        let lingers = self
            .lingers
            .iter()
            .map(|(_, until)| until.saturating_duration_since(now));
        let look = self.looks_in();
        doubt
            .chain(lingers)
            .chain(host.wait())
            .chain([look])
            .min()
            .map_or(look, |left| left + LATE)
    }

    fn looks_in(&self) -> Duration {
        let plays = self.known.iter().any(|known| known.clock.runs());
        let every = if plays { LOOK_AGAIN } else { LOOK_AGAIN_QUIET };
        every.saturating_sub(self.looked.elapsed())
    }

    fn look_again<H: Host<Ask = A>>(&mut self, listening: &Listening, host: &mut H) -> Result<()> {
        let now = Instant::now();
        for known in &mut self.known {
            known.state_due |= known.clock.doubt(now).is_some_and(|left| left.is_zero());
        }
        self.lingers.take_if(|(_, until)| *until <= now);
        if self.looks_in().is_zero() {
            self.list(listening, host)?;
        }
        Ok(())
    }

    fn due(&mut self, id: PlayerId, what: impl FnOnce(&mut Known)) {
        if let Some(known) = self.known.iter_mut().find(|known| known.id == id) {
            what(known);
        }
    }

    fn list<H: Host<Ask = A>>(&mut self, listening: &Listening, host: &mut H) -> Result<()> {
        self.looked = Instant::now();
        let mut before = std::mem::take(&mut self.known);
        for session in listening
            .manager
            .GetSessions()?
            .into_iter()
            .take(MOST_PLAYERS)
        {
            let Ok(key) = session.SourceAppUserModelId() else {
                continue;
            };
            let nth = self.known.iter().filter(|known| known.key == key).count();
            let same = before
                .iter()
                .position(|known| known.key == key && known.nth == nth)
                .map(|at| before.swap_remove(at));
            let next = if let Some(same) = same {
                Known {
                    handlers: Handlers::hear(session, same.id, &self.tell),
                    song_due: true,
                    state_due: true,
                    ..same
                }
            } else {
                self.count += 1;
                let id = PlayerId(self.count);
                Known {
                    id,
                    nth,
                    source: host.source(&key.to_string_lossy()),
                    key,
                    handlers: Handlers::hear(session, id, &self.tell),
                    song: Song::default(),
                    clock: Clock::start(&NOTHING, Instant::now()),
                    offers: Offers::default(),
                    modes: Modes::default(),
                    song_due: true,
                    state_due: true,
                    cover_due: true,
                    stuck: None,
                }
            };
            self.known.push(next);
        }
        if let Some(gone) = before.iter().find(|known| Some(known.id) == self.shown)
            && !gone.song.title.is_empty()
        {
            self.lingers = Some((gone.player(), Instant::now() + LINGER));
        }
        Ok(())
    }

    fn read<H: Host<Ask = A>>(&mut self, listening: &Listening, host: &mut H) {
        for known in &mut self.known {
            if known.source.kind == Kind::Ours {
                continue;
            }
            if !known.is_stuck() && std::mem::take(&mut known.song_due) {
                read_song(known);
            }
            if std::mem::take(&mut known.state_due) {
                read_state(known);
                known.song.ad |= is_ad(known);
            }
        }
        self.shown = self.pick(listening);
        if let Some(known) = self
            .known
            .iter_mut()
            .find(|known| Some(known.id) == self.shown)
            && !known.is_stuck()
            && std::mem::take(&mut known.cover_due)
        {
            read_cover(known);
        }
        let mut players = self
            .known
            .iter()
            .filter(|known| self.allowed(known))
            .map(Known::player)
            .collect::<Vec<_>>();
        let mut shown = players
            .iter()
            .position(|player| Some(player.id) == self.shown);
        let runs = shown.is_some_and(|at| players[at].clock.runs());
        if runs {
            self.lingers = None;
        } else if let Some((player, _)) = &self.lingers {
            players.push(player.clone());
            shown = Some(players.len() - 1);
        }
        self.publish(host, Snapshot { players, shown });
    }

    fn publish<H: Host<Ask = A>>(&self, host: &mut H, next: Snapshot) {
        let next = Arc::new(next);
        *self.snapshot.lock().unwrap_or_else(PoisonError::into_inner) = Arc::clone(&next);
        host.changed(&next);
    }

    const fn allowed(&self, known: &Known) -> bool {
        !known.song.title.is_empty()
            && match known.source.kind {
                Kind::Player => true,
                Kind::Browser => self.browsers,
                Kind::Ours => false,
            }
    }

    fn pick(&self, listening: &Listening) -> Option<PlayerId> {
        let there = || self.known.iter().filter(|known| self.allowed(known));
        let by_id = |id: Option<PlayerId>| there().find(|known| Some(known.id) == id);
        let front = listening.front();
        let front = || there().find(|known| Some(&known.key) == front.as_ref());
        by_id(self.pick)
            .or_else(|| by_id(self.shown).filter(|known| known.clock.runs()))
            .or_else(|| front().filter(|known| known.clock.runs()))
            .or_else(|| there().find(|known| known.clock.runs()))
            .or_else(|| by_id(self.shown))
            .or_else(front)
            .or_else(|| there().next())
            .map(|known| known.id)
    }

    fn wish<H: Host<Ask = A>>(&mut self, wish: Wish, listening: &Listening, host: &mut H) {
        let now = Instant::now();
        let at = |id: PlayerId| self.known.iter().position(|known| known.id == id);
        match wish {
            Wish::Pick(id) => self.pick = Some(id),
            Wish::Browsers(on) => self.browsers = on,
            Wish::Press(id, press) => {
                let Some(at) = at(id) else {
                    return host.refused(id);
                };
                if self.known[at].is_stuck() {
                    return host.refused(id);
                }
                let known = &mut self.known[at];
                let pauses = known.clock.runs();
                let modes = known.modes.pressed(press);
                if press == Press::Toggle {
                    known.clock = known.clock.toggled(now);
                }
                if press == Press::Toggle || modes != known.modes {
                    known.modes = modes;
                    self.read(listening, host);
                }
                let sent = send(self.known[at].session(), press, pauses, modes);
                self.answered(at, id, sent, host);
            }
            Wish::Seek { player, song, to } => {
                let Some(at) = at(player).filter(|at| self.known[*at].song.number == song) else {
                    return;
                };
                self.known[at].clock = self.known[at].clock.sought(to, now);
                self.read(listening, host);
                let sent = seek(self.known[at].session(), to);
                self.answered(at, player, sent, host);
            }
        }
    }

    fn answered<H: Host<Ask = A>>(
        &mut self,
        at: usize,
        id: PlayerId,
        sent: Result<bool>,
        host: &mut H,
    ) {
        if matches!(sent, Ok(true)) {
            return;
        }
        let known = &mut self.known[at];
        if sent.is_err_and(|err| err.code() == TIMED_OUT) {
            known.stuck = Some(Instant::now());
        }
        if let Ok(report) = report(known.session()) {
            known.clock = Clock::start(&report, Instant::now());
        }
        known.modes = modes(known.session());
        host.refused(id);
    }
}

const NOTHING: Report = Report {
    position: Duration::ZERO,
    length: Duration::ZERO,
    stamp: 0,
    age: None,
    playing: false,
    rate: 1.0,
};

fn send(session: &Session, press: Press, pauses: bool, modes: Modes) -> Result<bool> {
    wait(&match press {
        Press::Previous => session.TrySkipPreviousAsync(),
        Press::Toggle if pauses => session.TryPauseAsync(),
        Press::Toggle => session.TryPlayAsync(),
        Press::Next => session.TrySkipNextAsync(),
        Press::Shuffle => session.TryChangeShuffleActiveAsync(modes.shuffle),
        Press::Repeat => session.TryChangeAutoRepeatModeAsync(match modes.repeat {
            Repeat::Off => Repeats::None,
            Repeat::All => Repeats::List,
            Repeat::One => Repeats::Track,
        }),
    }?)
}

fn seek(session: &Session, to: Duration) -> Result<bool> {
    let start = session.GetTimelineProperties()?.StartTime()?.Duration;
    let to = i64::try_from(to.as_nanos() / u128::from(TICK_NANOS)).unwrap_or(i64::MAX);
    wait(&session.TryChangePlaybackPositionAsync(start.saturating_add(to))?)
}

fn read_song(known: &mut Known) {
    let properties = match known
        .session()
        .TryGetMediaPropertiesAsync()
        .and_then(|asked| wait(&asked))
    {
        Ok(properties) => properties,
        Err(err) => {
            if err.code() == TIMED_OUT {
                known.stuck = Some(Instant::now());
            }
            return;
        }
    };
    let title = text(properties.Title());
    let artist = Some(text(properties.Artist()))
        .filter(|artist| !artist.is_empty())
        .unwrap_or_else(|| text(properties.AlbumArtist()));
    known.cover_due = true;
    if known.song.title == title && known.song.artist == artist {
        return;
    }
    let first = known.song.number == 0;
    known.song = Song {
        number: SONGS.fetch_add(1, Ordering::Relaxed),
        title,
        artist,
        album: text(properties.AlbumTitle()),
        cover: None,
        video: properties
            .PlaybackType()
            .and_then(|played| played.Value())
            .is_ok_and(|played| played == Played::Video),
        ad: false,
    };
    if !first && let Ok(report) = report(known.session()) {
        known.clock = known.clock.next_song(&report, Instant::now());
    }
}

fn read_state(known: &mut Known) {
    known.offers = offers(known.session());
    known.modes = modes(known.session());
    let now = Instant::now();
    let doubted = known.clock.doubt(now).is_some_and(|left| left.is_zero());
    let Ok(report) = report(known.session()) else {
        if doubted {
            known.clock = known.clock.settled();
        }
        return;
    };
    known.clock = if doubted {
        Clock::start(&report, now)
    } else {
        known.clock.heard(&report, now)
    };
}

fn is_ad(known: &Known) -> bool {
    const LONGEST_AD: Duration = Duration::from_secs(90);
    let skips = known.offers.previous || known.offers.next;
    let short = known
        .clock
        .length()
        .is_some_and(|length| length <= LONGEST_AD);
    let key = known.key.to_string_lossy().to_ascii_lowercase();
    short && !skips && known.song.album.is_empty() && key.contains("spotify")
}

fn read_cover(known: &mut Known) {
    let bytes = known
        .session()
        .TryGetMediaPropertiesAsync()
        .and_then(|asked| wait(&asked))
        .and_then(|properties| cover(&properties));
    match bytes {
        Ok(bytes) if known.song.cover.as_deref() != Some(&bytes) => {
            known.song.cover = Some(bytes.into());
        }
        Err(err) if err.code() == TIMED_OUT => known.stuck = Some(Instant::now()),
        _ => {}
    }
}

fn offers(session: &Session) -> Offers {
    let Ok(controls) = session.GetPlaybackInfo().and_then(|info| info.Controls()) else {
        return Offers::default();
    };
    let on = |read: Result<bool>| read.unwrap_or_default();
    Offers {
        previous: on(controls.IsPreviousEnabled()),
        toggle: on(controls.IsPlayPauseToggleEnabled())
            || on(controls.IsPlayEnabled())
            || on(controls.IsPauseEnabled()),
        next: on(controls.IsNextEnabled()),
        seek: on(controls.IsPlaybackPositionEnabled()),
        shuffle: on(controls.IsShuffleEnabled()),
        repeat: on(controls.IsRepeatEnabled()),
    }
}

fn modes(session: &Session) -> Modes {
    let Ok(info) = session.GetPlaybackInfo() else {
        return Modes::default();
    };
    let repeat = info.AutoRepeatMode().and_then(|mode| mode.Value());
    Modes {
        shuffle: info
            .IsShuffleActive()
            .and_then(|on| on.Value())
            .unwrap_or_default(),
        repeat: match repeat {
            Ok(Repeats::List) => Repeat::All,
            Ok(Repeats::Track) => Repeat::One,
            _ => Repeat::Off,
        },
    }
}

const fn hidden(letter: char) -> bool {
    matches!(
        letter,
        '\u{200B}' | '\u{200E}' | '\u{200F}' | '\u{202A}'..='\u{202E}' | '\u{2060}'..='\u{2069}' | '\u{FEFF}'
    )
}

fn text(read: Result<HSTRING>) -> String {
    let read = read.map_or_default(|text| text.to_string_lossy());
    let plain = read
        .chars()
        .filter(|letter| !hidden(*letter))
        .map(|letter| if letter.is_control() { ' ' } else { letter })
        .take(MAX_TEXT)
        .collect::<String>();
    plain.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn cover(properties: &Properties) -> Result<Vec<u8>> {
    let stream = wait(&properties.Thumbnail()?.OpenReadAsync()?)?.cast()?;
    let bytes = contents(&stream)?;
    if DRAWN_AS_IS.iter().any(|start| bytes.starts_with(start)) {
        return Ok(bytes);
    }
    as_png(&stream).map_err(|_| Error::empty())
}

fn contents(stream: &IRandomAccessStream) -> Result<Vec<u8>> {
    let size = stream.Size()?;
    let size = u32::try_from(size.min(MAX_COVER + 1)).unwrap_or_default();
    if size == 0 || u64::from(size) > MAX_COVER {
        return Err(Error::empty());
    }
    stream.Seek(0)?;
    let buffer = Buffer::Create(size)?;
    let read = wait_read(&stream.ReadAsync(&buffer, size, InputStreamOptions::None)?)?;
    let reader = DataReader::FromBuffer(&read)?;
    let mut bytes = vec![0; read.Length()? as usize];
    reader.ReadBytes(&mut bytes)?;
    Ok(bytes)
}

fn as_png(stream: &IRandomAccessStream) -> Result<Vec<u8>> {
    stream.Seek(0)?;
    let decoder = wait(&BitmapDecoder::CreateAsync(stream)?)?;
    if decoder.PixelWidth()?.max(decoder.PixelHeight()?) > WIDEST_COVER {
        return Err(Error::empty());
    }
    let picture = wait(
        &decoder
            .GetSoftwareBitmapConvertedAsync(BitmapPixelFormat::Bgra8, BitmapAlphaMode::Straight)?,
    )?;
    let png = InMemoryRandomAccessStream::new()?.cast()?;
    let encoder = wait(&BitmapEncoder::CreateAsync(
        BitmapEncoder::PngEncoderId()?,
        &png,
    )?)?;
    encoder.SetSoftwareBitmap(&picture)?;
    wait_action(&encoder.FlushAsync()?)?;
    contents(&png)
}

fn ticks(ticks: i64) -> Duration {
    Duration::from_nanos(
        u64::try_from(ticks)
            .unwrap_or_default()
            .saturating_mul(TICK_NANOS),
    )
}

fn report(session: &Session) -> Result<Report> {
    let info = session.GetPlaybackInfo()?;
    let timeline = session.GetTimelineProperties()?;
    let start = timeline.StartTime()?.Duration;
    let past = |time: i64| ticks(time.saturating_sub(start));
    let length = past(timeline.EndTime()?.Duration);
    let position = past(timeline.Position()?.Duration);
    let stamp = timeline.LastUpdatedTime()?.UniversalTime;
    Ok(Report {
        position: if length.is_zero() {
            position
        } else {
            position.min(length)
        },
        length,
        stamp,
        age: age(stamp),
        playing: info.PlaybackStatus()? == PlaybackStatus::Playing,
        rate: info
            .PlaybackRate()
            .and_then(|rate| rate.Value())
            .ok()
            .filter(|rate| (0.25..=4.0).contains(rate))
            .unwrap_or(1.0),
    })
}

fn age(stamp: i64) -> Option<Duration> {
    let since = stamp
        .checked_sub(UNIX_EPOCH_TICKS)
        .filter(|since| *since > 0)?;
    let at = SystemTime::UNIX_EPOCH.checked_add(ticks(since))?;
    Some(at.elapsed().unwrap_or_default())
}
