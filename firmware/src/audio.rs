use cardputer_adv::{AudioPins, Decibels, I2cBus, Percent};
use embassy_sync::{blocking_mutex::raw::CriticalSectionRawMutex, signal::Signal};
use finch_boot::panel::{Panel, Request};
use finch_runtime::App;
use finch_voice::{
    MAX_SAMPLES, RATE,
    board::{Command, Control, Error, Event, Voice},
};
use static_cell::ConstStaticCell;

static AUDIO: Control = Control::new();
static READY: Signal<CriticalSectionRawMutex, ()> = Signal::new();
static PCM: ConstStaticCell<[i16; MAX_SAMPLES]> = ConstStaticCell::new([0; MAX_SAMPLES]);

#[embassy_executor::task]
pub async fn run(pins: AudioPins, bus: &'static I2cBus) {
    if let Ok(mut voice) = Voice::new(pins, bus, Decibels(18), Percent::new(80)).await {
        READY.signal(());
        voice.run(&AUDIO, PCM.take()).await
    }
}

pub fn submit(request: Request<'_>) -> bool {
    AUDIO
        .try_submit(match request {
            Request::Record => Command::Record { samples: RATE },
            Request::Play(note) => Command::Play(note.clone()),
            Request::ListenSstv => Command::ListenSstv,
            Request::Stop => Command::Stop,
        })
        .is_ok()
}

pub fn update(panel: &mut Panel, app: &mut App) -> bool {
    if READY.try_take().is_some() {
        panel.ready(app);
        return true;
    }
    let Some(result) = AUDIO.try_event() else {
        return false;
    };
    panel.notice = match result {
        Ok(Event::Recorded(note)) => {
            panel.note = Some(note);
            None
        }
        Ok(Event::Thumbnail(bitmap)) => {
            app.image(&bitmap);
            Some("Robot36 ready   Esc then Tab twice")
        }
        Ok(Event::Played | Event::Stopped) => None,
        Err(Error::Shutdown) => {
            panel.shutdown_fault(app);
            return true;
        }
        Err(Error::Sstv(_)) => Some("No complete Robot36 image   S retry"),
        Err(_) => Some("Audio failed   Try again"),
    };
    panel.ready(app);
    true
}
