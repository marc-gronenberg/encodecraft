use crate::app::App;
use crate::commands::AppCommand;
use crate::text;
use crate::words::AppWords;
use craft::host::PickRequest;
use craft::theme::variant::Tone;
use craft::ui::buttons::Button;
use craft::ui::choice::{Checkbox, Segmented};
use craft::ui::contract::{Bind, Entry, Props as _, Show as _, ShowContainer as _, Sizing};
use craft::ui::display::{Shade, Text};
use craft::ui::form::{Field, FieldGroup, Help};
use craft::ui::layout_components::Stack;
use craft::ui::notices::Notice;
use craft::ui::patterns::form_dialogs::{PathEntry, PathRow};
use craft::ui::pickers::Select;
use craft::ui::runtime::env::{Env, Label};
use craft::ui::sections::{Panel, Section};
use craft::ui::text::NumberField;
use egui::Ui;
use encodecraft_core::{Channels, Container, DnxProfile, FrameRate, HapProfile, OutputFormat, ProResProfile, RateChoice, Settings, Speed, VideoRate};
use encodecraft_queue::{Action, Item, Status};

const SIZES: [((u32, u32), &str); 5] = [
    ((3840, 2160), "4K (3840 × 2160)"),
    ((2560, 1440), "2560 × 1440"),
    ((1920, 1080), "Full HD (1920 × 1080)"),
    ((1280, 720), "HD (1280 × 720)"),
    ((854, 480), "854 × 480"),
];
const FRAME_RATES: [(u32, u32); 8] = [(24_000, 1001), (24, 1), (25, 1), (30_000, 1001), (30, 1), (50, 1), (60_000, 1001), (60, 1)];
const BIT_RATES: [u32; 8] = [64, 96, 128, 160, 192, 224, 256, 320];
/// The bit rate, in Mbit/s, a file starts with when the user switches from quality to bit rate.
const FIRST_BIT_RATE: u32 = 12_000;

/// The formats of home cinema go beyond the others' bit rates.
const HIGH_BIT_RATES: [u32; 3] = [384, 448, 640];

/// How the size of a file is controlled.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Rate {
    Quality,
    BitRate,
}

/// The settings of the selected items, read from the first; a change goes to all of them.
pub fn show(ui: &mut Ui, app: &mut App) {
    let words = Env::of(ui).words::<AppWords>();
    let selected = app.selected();
    Panel::new(words.settings.clone()).titled().show(ui, |ui, _| match selected.first() {
        Some(first) => settings(ui, app, first, &selected),
        None => {
            Text::new(words.nothing_selected.clone()).shade(Shade::Muted).show(ui);
        }
    });
}

fn settings(ui: &mut Ui, app: &mut App, item: &Item, selected: &[Item]) {
    let env = Env::of(ui);
    let words = env.words::<AppWords>();
    let several = selected.len() > 1;
    let editable = !selected.iter().any(|item| item.status.is_encoding());
    let mut after = item.settings.clone();
    Stack::new().fill_width().show(ui, |ui, _| {
        if several {
            let count = selected.len() as u64;
            Text::new(words.several.text(count, &env.format().integer(count))).show(ui);
        } else {
            source(ui, app, item);
        }
        if !editable {
            Text::new(words.running.clone()).shade(Shade::Muted).show(ui);
        }
        preset(ui, app, item, editable);
        if after.format.has_video() {
            Section::new(words.picture.clone()).show(ui, |ui, _| picture(ui, &mut after, editable));
        }
        Section::new(words.sound.clone()).show(ui, |ui, _| sound(ui, &mut after, editable));
        Section::new(words.output.clone()).show(ui, |ui, _| output(ui, app, item, several, editable));
    });
    if after != item.settings {
        app.edit_selected(&item.settings, &after);
    }
}

/// What the source holds and how its last run ended.
fn source(ui: &mut Ui, app: &mut App, item: &Item) {
    let env = Env::of(ui);
    let words = env.words::<AppWords>();
    Text::new(text::file_name(&item.source)).show(ui);
    match &item.info {
        None => {
            Text::new(words.reading.clone()).shade(Shade::Muted).show(ui);
        }
        Some(Ok(info)) => {
            if info.video.is_none() && item.settings.format.has_video() {
                Notice::new(Tone::Warn, words.choose_sound.clone()).show(ui);
            }
            for line in text::media(&env, info) {
                Text::new(line).shade(Shade::Muted).show(ui);
            }
        }
        Some(Err(error)) => {
            Notice::new(Tone::Bad, text::error(&env, error)).show(ui);
        }
    }
    match &item.status {
        Status::Done(report) => {
            for warning in &report.warnings {
                Notice::new(Tone::Warn, text::warning(&env, *warning)).show(ui);
            }
            if Button::command(AppCommand::Reveal).show(ui).clicked() {
                app.fire(AppCommand::Reveal);
            }
        }
        // A file that cannot be read says so above already.
        Status::Failed { error, .. } if !matches!(item.info, Some(Err(_))) => {
            Notice::new(Tone::Bad, text::error(&env, error)).show(ui);
        }
        _ => {}
    }
}

fn preset(ui: &mut Ui, app: &mut App, item: &Item, editable: bool) {
    let words = Env::of(ui).words::<AppWords>();
    let before = item.preset.clone().unwrap_or_default();
    let entries = app.preset_entries(&words, &before);
    let (mut name, mut format) = (before.clone(), item.settings.format);
    let prefs = app.store.get();
    let formats: Vec<Entry<OutputFormat>> = OutputFormat::ALL
        .into_iter()
        .filter(|known| prefs.offers(*known) || *known == format)
        .map(|format| Entry::new(format, text::format_name(format)))
        .collect();
    FieldGroup::new(words.preset.clone()).show(ui, |ui, _| {
        Field::new(words.preset.clone()).enabled(editable).show(ui, |ui, _| {
            Select::new(words.preset.clone(), Bind::bound(&mut name), &entries).placeholder(words.custom.clone()).sizing(Sizing::FillWidth).show(ui);
        });
        Field::new(words.format.clone()).enabled(editable).show(ui, |ui, _| {
            Select::new(words.format.clone(), Bind::bound(&mut format), &formats).sizing(Sizing::FillWidth).show(ui);
        });
    });
    if name != before {
        app.choose_preset(&name);
    } else if format != item.settings.format {
        app.edit_selected(&item.settings, &Settings { format, ..item.settings.clone() });
    }
}

fn pick<T: craft::behavior::Value>(ui: &mut Ui, label: &Label, value: &mut T, entries: &[Entry<T>], enabled: bool) {
    Field::new(label.clone()).enabled(enabled).show(ui, |ui, _| {
        Select::new(label.clone(), Bind::bound(&mut *value), entries).sizing(Sizing::FillWidth).show(ui);
    });
}

fn picture(ui: &mut Ui, settings: &mut Settings, on: bool) {
    let env = Env::of(ui);
    let words = env.words::<AppWords>();
    let mut sizes = vec![Entry::new(None, words.like_source.clone())];
    sizes.extend(SIZES.map(|(size, name)| Entry::new(Some(size), name)));
    if let Some((w, h)) = settings.max_size
        && !SIZES.iter().any(|(size, _)| *size == (w, h))
    {
        sizes.push(Entry::new(Some((w, h)), format!("{w} × {h}")));
    }
    let fps = |rate: FrameRate| {
        let value = rate.as_f64();
        words.fps.fill(&[("n", &env.format().number(value, text::decimals(value)))])
    };
    let mut rates = vec![Entry::new(None, words.like_source.clone())];
    let known: Vec<FrameRate> = FRAME_RATES.into_iter().filter_map(|(num, den)| FrameRate::new(num, den)).collect();
    let own = settings.frame_rate.filter(|rate| !known.contains(rate));
    rates.extend(known.iter().chain(&own).map(|rate| Entry::new(Some((rate.num(), rate.den())), fps(*rate))));
    let mut rate = settings.frame_rate.map(|rate| (rate.num(), rate.den()));
    FieldGroup::new(words.picture.clone()).show(ui, |ui, _| {
        let types = settings.format.containers();
        if types.len() > 1 {
            let mut container = settings.container();
            let names = types.iter().map(|known| Entry::new(Some(*known), container_name(*known))).collect::<Vec<_>>();
            pick(ui, &words.file_type, &mut container, &names, on);
            if container != settings.container() {
                settings.container = container;
            }
        }
        pick(ui, &words.size, &mut settings.max_size, &sizes, on);
        pick(ui, &words.frame_rate, &mut rate, &rates, on);
        profile(ui, &words, settings, on);
        rate_control(ui, &words, settings, on);
    });
    settings.frame_rate = rate.and_then(|(num, den)| FrameRate::new(num, den));
}

fn container_name(container: Container) -> &'static str {
    match container {
        Container::Mp4 => "MP4",
        Container::Mov => "MOV",
        Container::Mkv => "MKV",
        Container::WebM => "WebM",
        Container::Ts => "MPEG-TS",
        Container::Avi => "AVI",
        Container::Mxf => "MXF",
    }
}

fn profile(ui: &mut Ui, words: &AppWords, settings: &mut Settings, on: bool) {
    match settings.format {
        OutputFormat::ProRes => {
            let profiles =
                [(ProResProfile::Proxy, "422 Proxy"), (ProResProfile::Lt, "422 LT"), (ProResProfile::Standard, "422"), (ProResProfile::Hq, "422 HQ")]
                    .map(|(profile, name)| Entry::new(profile, name));
            pick(ui, &words.profile, &mut settings.prores, &profiles, on);
        }
        OutputFormat::DnxHr => {
            let profiles = [(DnxProfile::Lb, "LB"), (DnxProfile::Sq, "SQ"), (DnxProfile::Hq, "HQ"), (DnxProfile::Hqx, "HQX (10 bit)")]
                .map(|(profile, name)| Entry::new(profile, name));
            pick(ui, &words.profile, &mut settings.dnxhr, &profiles, on);
        }
        OutputFormat::Hap => {
            let profiles = [(HapProfile::Hap, "Hap"), (HapProfile::HapQ, "Hap Q")].map(|(profile, name)| Entry::new(profile, name));
            pick(ui, &words.profile, &mut settings.hap, &profiles, on);
        }
        _ => {}
    }
}

fn rate_control(ui: &mut Ui, words: &AppWords, settings: &mut Settings, on: bool) {
    let choice = settings.format.video_rate();
    if choice == RateChoice::Fixed {
        return;
    }
    let was = if matches!(settings.video_rate, VideoRate::Quality(_)) { Rate::Quality } else { Rate::BitRate };
    let mut rate = was;
    let rates = [Entry::new(Rate::Quality, words.by_quality.clone()), Entry::new(Rate::BitRate, words.by_bit_rate.clone())];
    if choice == RateChoice::QualityOrBitRate {
        Field::new(words.rate.clone()).enabled(on).show(ui, |ui, _| {
            Segmented::new(words.rate.clone(), Bind::bound(&mut rate), &rates).show(ui);
        });
    }
    match settings.video_rate {
        _ if rate != was => {
            let standard = Settings::new(settings.format).video_rate;
            settings.video_rate = if rate == Rate::Quality { standard } else { VideoRate::Average(FIRST_BIT_RATE) };
        }
        VideoRate::Quality(quality) => {
            let mut value = Some(f64::from(quality));
            Field::new(words.quality.clone()).enabled(on).help(Help::Text(words.quality_help.clone())).show(ui, |ui, _| {
                NumberField::new(words.quality.clone(), Bind::bound(&mut value)).range(0.0..=51.0).step(1.0).show(ui);
            });
            settings.video_rate = VideoRate::Quality(value.map_or(quality, |value| value as f32));
        }
        // A bit rate kept from another format, which this one does not use.
        VideoRate::Average(_) if choice == RateChoice::Quality => {}
        VideoRate::Average(kbps) => {
            let mut value = Some(f64::from(kbps) / 1000.0);
            Field::new(words.bit_rate.clone()).enabled(on).show(ui, |ui, _| {
                NumberField::new(words.bit_rate.clone(), Bind::bound(&mut value)).range(0.1..=500.0).step(1.0).unit("Mbit/s").show(ui);
            });
            settings.video_rate = VideoRate::Average(value.map_or(kbps, |value| (value * 1000.0).round() as u32));
        }
    }
    if encodecraft_core::KNOWS_HARDWARE && settings.format.has_hardware() {
        Checkbox::new(Bind::bound(&mut settings.hardware)).label(words.hardware.clone()).enabled(on).show(ui);
        if settings.hardware {
            return;
        }
    }
    // Only the built-in H.264 encoder has a choice of speeds.
    if settings.format != OutputFormat::H264 {
        return;
    }
    let speeds = [
        Entry::new(Speed::Fast, words.fast.clone()),
        Entry::new(Speed::Balanced, words.balanced.clone()),
        Entry::new(Speed::Best, words.best.clone()),
    ];
    pick(ui, &words.speed, &mut settings.speed, &speeds, on);
}

fn sound(ui: &mut Ui, settings: &mut Settings, on: bool) {
    let env = Env::of(ui);
    let words = env.words::<AppWords>();
    let channels = [
        Entry::new(Channels::Source, words.like_source.clone()),
        Entry::new(Channels::Stereo, words.stereo.clone()),
        Entry::new(Channels::Mono, words.mono.clone()),
    ];
    let kbps = |rate: u32| Entry::new(rate, format!("{} kbit/s", env.format().integer(rate)));
    let mut rates = BIT_RATES.to_vec();
    if matches!(settings.format, OutputFormat::Ac3 | OutputFormat::Eac3) {
        rates.extend(HIGH_BIT_RATES);
    }
    let known = rates.contains(&settings.audio_kbps);
    let mut rates: Vec<Entry<u32>> = rates.into_iter().map(kbps).collect();
    if !known {
        rates.push(kbps(settings.audio_kbps));
    }
    FieldGroup::new(words.sound.clone()).show(ui, |ui, _| {
        if settings.format.has_audio_rate() {
            pick(ui, &words.bit_rate, &mut settings.audio_kbps, &rates, on);
        }
        pick(ui, &words.channels, &mut settings.channels, &channels, on);
    });
}

fn output(ui: &mut Ui, app: &mut App, item: &Item, several: bool, on: bool) {
    let words = Env::of(ui).words::<AppWords>();
    if !several {
        let mut path = item.output.display().to_string();
        let extension = item.settings.extension();
        let request = PickRequest::save("output")
            .filter(text::format_name(item.settings.format), &[extension])
            .directory(item.output.parent().unwrap_or(&item.output))
            .file_name(text::file_name(&item.output))
            .suggested_extension(extension);
        let mut picked = None;
        Field::new(words.file.clone()).enabled(on).show(ui, |ui, _| {
            picked = PathRow::new(words.file.clone(), Bind::bound(&mut path)).entry(PathEntry::Picked).pick(request.clone()).show(ui).picked;
        });
        if let Some(path) = picked {
            // The panel asked before it answered a file that is there.
            app.apply(Action::SetOutput { id: item.id, output: path.into(), overwrite: true });
        }
    }
    for command in [AppCommand::Duplicate, AppCommand::SavePreset] {
        Button::command(command).show(ui);
    }
}
