use crate::app::App;
use crate::encoding_panel::picture as preview_picture;
use crate::text;
use crate::words::AppWords;
use craft::behavior::ColumnWidth;
use craft::host::PickRequest;
use craft::theme::variant::Tone;
use craft::ui::choice::{Checkbox, Segmented};
use craft::ui::contract::{Bind, Entry, Props as _, Show as _, ShowContainer as _, Sizing};
use craft::ui::dialog::Dialog;
use craft::ui::display::{PictureSize, Shade, Text};
use craft::ui::form::{Field, FieldGroup, Help};
use craft::ui::layout::CellAlign;
use craft::ui::layout_components::{Grid, Stack};
use craft::ui::notices::Notice;
use craft::ui::patterns::form_dialogs::{PathEntry, PathRow};
use craft::ui::pickers::Select;
use craft::ui::runtime::env::{Env, Label};
use craft::ui::sections::{DialogRole, FooterButton};
use craft::ui::text::NumberField;
use egui::Ui;
use encodecraft_core::{Channels, Container, DnxProfile, FrameRate, HapProfile, OutputFormat, ProResProfile, RateChoice, Settings, Speed, VideoRate};
use encodecraft_queue::{Action, Item, ItemId, Status};
use std::path::PathBuf;

const SUMMARY_WIDTH: ColumnWidth = ColumnWidth::Controls(11.0);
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

/// The page of settings the dialog shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Page {
    Video,
    Audio,
}

/// The export settings while their dialog is open. Nothing changes in the queue before OK.
pub struct Export {
    ids: Vec<ItemId>,
    /// The first item's settings when the dialog opened: OK changes only what differs from them.
    before: Settings,
    settings: Settings,
    /// The preset the settings are, `None` once one was changed.
    preset: Option<String>,
    /// Another place for the output, which the user picked.
    output: Option<PathBuf>,
    page: Page,
}

impl Export {
    pub fn new(ids: Vec<ItemId>, first: &Item) -> Self {
        let settings = first.settings.clone();
        Export { ids, before: settings.clone(), settings, preset: first.preset.clone(), output: None, page: Page::Video }
    }
}

/// Shows the dialog while it is open.
pub fn show(ui: &mut Ui, app: &mut App) {
    let Some(mut export) = app.export.take() else { return };
    let items: Vec<Item> = app.snapshot.items.iter().filter(|item| export.ids.contains(&item.id)).cloned().collect();
    let Some(first) = items.first() else { return };
    let env = Env::of(ui);
    let words = env.words::<AppWords>();
    let editable = !items.iter().any(|item| item.status.is_encoding());
    let ok = env.words::<craft::ui::runtime::words::CommonWords>().ok.clone();
    let cancel = env.words::<craft::ui::runtime::words::CommonWords>().cancel.clone();
    let shown = Dialog::new(words.export_settings.clone())
        .buttons([FooterButton::new(cancel, DialogRole::Cancel), FooterButton::new(ok, DialogRole::Accept).enabled(editable)])
        .show(ui, |ui, _| {
            let columns = vec![SUMMARY_WIDTH, ColumnWidth::Controls(14.0)];
            Grid::of_columns(columns).cells(CellAlign::Top).show(ui, |ui, _| {
                Stack::new().show(ui, |ui, _| summary(ui, &env, &words, &items, first, &export));
                Stack::new().show(ui, |ui, _| settings(ui, app, &words, first, items.len() > 1, editable, &mut export));
            });
        });
    if shown.output.picked == Some(1) {
        accept(app, export, &items);
    } else if shown.output.closed.is_none() {
        app.export = Some(export);
    }
}

/// Changes the queue as the dialog says.
fn accept(app: &mut App, export: Export, items: &[Item]) {
    let preset = export.preset.as_deref().and_then(|name| app.preset_named(name)).filter(|preset| preset.settings == export.settings);
    for item in items {
        if let Some(preset) = &preset {
            if item.preset.as_ref() != Some(&preset.name) {
                app.apply(Action::SetPreset { id: item.id, preset: preset.clone() });
            }
            continue;
        }
        let settings = crate::edit::carry(&export.before, &export.settings, &item.settings);
        if settings != item.settings {
            app.apply(Action::SetSettings { id: item.id, settings });
        }
    }
    if let (Some(output), [item]) = (export.output, items) {
        let place = output.with_extension(export.settings.extension());
        // The panel asked before it answered a file that is there, but not about one with another ending.
        let overwrite = place == output;
        app.apply(Action::SetOutput { id: item.id, output: place, overwrite });
    }
}

/// The source, and what will become of it.
fn summary(ui: &mut Ui, env: &Env, words: &AppWords, items: &[Item], first: &Item, export: &Export) {
    if items.len() > 1 {
        let count = items.len() as u64;
        Text::new(words.several.text(count, &env.format().integer(count))).show(ui);
    } else {
        if !matches!(&first.info, Some(Ok(info)) if info.video.is_none()) {
            // A column of its own gives the picture the width its height follows from.
            Grid::of_columns(vec![SUMMARY_WIDTH]).show(ui, |ui, _| preview_picture(ui, words, first.picture.as_ref(), PictureSize::Fill));
        }
        Text::new(words.source_named.fill(&[("name", &text::file_name(&first.source))])).show(ui);
        match &first.info {
            None => {
                Text::new(words.reading.clone()).shade(Shade::Muted).show(ui);
            }
            Some(Ok(info)) => {
                for line in text::media(env, info) {
                    Text::new(line).shade(Shade::Muted).show(ui);
                }
                if info.video.is_none() && export.settings.format.has_video() {
                    Notice::new(Tone::Warn, words.choose_sound.clone()).show(ui);
                }
            }
            Some(Err(error)) => {
                Notice::new(Tone::Bad, text::error(env, error)).show(ui);
            }
        }
    }
    let output = export.output.as_ref().unwrap_or(&first.output).with_extension(export.settings.extension());
    let name = if items.len() > 1 { words.output.as_str().to_owned() } else { words.output_named.fill(&[("name", &text::file_name(&output))]) };
    Text::new(name).show(ui);
    for line in text::settings(env, &export.settings).lines() {
        Text::new(line.to_owned()).shade(Shade::Muted).show(ui);
    }
    match &first.status {
        Status::Done(report) => {
            for warning in &report.warnings {
                Notice::new(Tone::Warn, text::warning(env, *warning)).show(ui);
            }
        }
        // A file that cannot be read says so above already.
        Status::Failed { error, .. } if !matches!(first.info, Some(Err(_))) => {
            Notice::new(Tone::Bad, text::error(env, error)).show(ui);
        }
        Status::Encoding { .. } => {
            Text::new(words.running.clone()).shade(Shade::Muted).show(ui);
        }
        _ => {}
    }
}

fn settings(ui: &mut Ui, app: &App, words: &AppWords, item: &Item, several: bool, on: bool, export: &mut Export) {
    let (was, preset_was) = (export.settings.clone(), export.preset.clone().unwrap_or_else(|| text::NO_PRESET.to_owned()));
    let (mut format, mut preset) = (was.format, preset_was.clone());
    let formats = app.format_entries(Some(format));
    let presets = app.preset_entries(words, &preset);
    FieldGroup::new(words.export_settings.clone()).show(ui, |ui, _| {
        pick(ui, &words.format, &mut format, &formats, on);
        Field::new(words.preset.clone()).enabled(on).show(ui, |ui, _| {
            Select::new(words.preset.clone(), Bind::bound(&mut preset), &presets)
                .placeholder(words.custom.clone())
                .sizing(Sizing::FillWidth)
                .show(ui);
        });
        if !several {
            output(ui, words, item, on, export);
        }
    });
    let chosen = if preset != preset_was { app.preset_named(&preset) } else { app.preset_for(format).filter(|_| format != was.format) };
    if let Some(preset) = chosen {
        export.settings = preset.settings;
        export.preset = Some(preset.name);
        return;
    }
    export.settings.format = format;
    if format.has_video() {
        let pages = [Entry::new(Page::Video, words.video.clone()), Entry::new(Page::Audio, words.audio.clone())];
        Segmented::new(words.export_settings.clone(), Bind::bound(&mut export.page), &pages).show(ui);
    }
    if format.has_video() && export.page == Page::Video {
        picture(ui, &mut export.settings, on);
    } else {
        sound(ui, &mut export.settings, on);
    }
    if export.settings != was {
        export.preset = None;
    }
}

/// Where the output goes; its ending follows the format.
fn output(ui: &mut Ui, words: &AppWords, item: &Item, on: bool, export: &mut Export) {
    let extension = export.settings.extension();
    let place = export.output.as_ref().unwrap_or(&item.output).with_extension(extension);
    let mut path = place.display().to_string();
    let request = PickRequest::save("output")
        .filter(text::format_name(export.settings.format), &[extension])
        .directory(place.parent().unwrap_or(&place))
        .file_name(text::file_name(&place))
        .suggested_extension(extension);
    let mut picked = None;
    Field::new(words.output_file.clone()).enabled(on).show(ui, |ui, _| {
        picked = PathRow::new(words.output_file.clone(), Bind::bound(&mut path)).entry(PathEntry::Picked).pick(request.clone()).show(ui).picked;
    });
    if let Some(path) = picked {
        export.output = Some(path.into());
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
