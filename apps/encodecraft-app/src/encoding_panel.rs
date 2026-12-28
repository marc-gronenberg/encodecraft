use crate::app::App;
use crate::text;
use crate::words::AppWords;
use craft::behavior::ColumnWidth;
use craft::ui::contract::{Props as _, RowAlign, Scroll, Show as _, ShowContainer as _, Sizing};
use craft::ui::display::{EmptyFace, Picture, PictureSize, Progress, Shade, Text};
use craft::ui::layout::CellAlign;
use craft::ui::layout_components::{Grid, Row, Stack};
use craft::ui::list::ThumbAspect;
use craft::ui::primitives::textures::Revision;
use craft::ui::runtime::env::Env;
use egui::{ColorImage, Ui};
use encodecraft_core::Preview;
use encodecraft_fetch::State;
use encodecraft_queue::{Item, Status};
use std::sync::Arc;
use std::time::Duration;

/// The preview's width in heights of a control.
const PREVIEW_WIDTH: f32 = 9.0;

/// What is being encoded and downloaded, with how far it is.
pub fn show(ui: &mut Ui, app: &mut App) {
    let env = Env::of(ui);
    let words = env.words::<AppWords>();
    Stack::new().fill().scroll(Scroll::vertical()).show(ui, |ui, _| {
        let running = app.snapshot.items.iter().find(|item| item.status.is_encoding());
        if let Some(item) = running {
            encoding(ui, app, &env, &words, item);
        }
        for download in &app.downloads_shown {
            let (progress, left) = match &download.state {
                State::Reading => (Progress::indeterminate(), words.page.as_str().to_owned()),
                State::Loading { progress, remaining } => (Progress::new(*progress), time_left(&env, &words, *remaining)),
                _ => continue,
            };
            Text::new(words.downloading.fill(&[("name", &download.title)])).show(ui);
            progress.label(words.loading.clone()).sizing(Sizing::FillWidth).show(ui);
            Text::new(left).shade(Shade::Muted).show(ui);
        }
        if running.is_none() && app.downloading().is_none() {
            Text::new(words.not_encoding.clone()).shade(Shade::Muted).show(ui);
        }
    });
}

fn encoding(ui: &mut Ui, app: &App, env: &Env, words: &AppWords, item: &Item) {
    let Status::Encoding { progress, elapsed, remaining } = &item.status else { return };
    let video = item.settings.format.has_video();
    let mut columns = vec![ColumnWidth::fill(1.0)];
    if video {
        columns.insert(0, ColumnWidth::Controls(PREVIEW_WIDTH));
    }
    Grid::of_columns(columns).cells(CellAlign::Top).fill_width().show(ui, |ui, _| {
        if video {
            picture(ui, words, app.snapshot.reached.as_ref().or(item.picture.as_ref()), PictureSize::Fill);
        }
        Stack::new().fill_width().show(ui, |ui, _| {
            Text::new(words.source_named.fill(&[("name", &text::file_name(&item.source))])).show(ui);
            Text::new(words.output_named.fill(&[("name", &text::file_name(&item.output))])).show(ui);
            let made = match &item.preset {
                Some(name) => app.preset_label(name),
                None => format!("{}, {}", text::format_name(item.settings.format), words.custom.as_str()),
            };
            Text::new(made).shade(Shade::Muted).show(ui);
            Progress::new(*progress).label(words.encoding.clone()).sizing(Sizing::FillWidth).show(ui);
            Row::new().fill_width().align(RowAlign::SpaceBetween).show(ui, |ui, _| {
                let elapsed = text::duration(env, elapsed.as_secs_f64());
                Text::new(words.elapsed.fill(&[("time", &elapsed)])).shade(Shade::Muted).show(ui);
                Text::new(time_left(env, words, *remaining)).shade(Shade::Muted).show(ui);
            });
        });
    });
}

fn time_left(env: &Env, words: &AppWords, remaining: Option<Duration>) -> String {
    match remaining {
        Some(left) => words.remaining.fill(&[("time", &text::duration(env, left.as_secs_f64()))]),
        None => words.estimating.as_str().to_owned(),
    }
}

/// `preview`, or a frame for the one to come.
pub fn picture(ui: &mut Ui, words: &AppWords, preview: Option<&Arc<Preview>>, extent: PictureSize) {
    let Some(preview) = preview else {
        let empty = || ColorImage::filled([16, 9], egui::Color32::BLACK);
        Picture::new(words.preview.clone(), 0, empty).aspect(ThumbAspect::new(16, 9)).extent(extent).empty_face(EmptyFace::Waiting).show(ui);
        return;
    };
    let (width, height) = (preview.width, preview.height);
    let image = || ColorImage::from_rgba_unmultiplied([width as usize, height as usize], &preview.rgba);
    // One slot for each size, whose picture changes with the preview.
    Picture::new(words.preview.clone(), 1, image)
        .revision(Revision::of(&preview.id))
        .aspect(ThumbAspect::of_size(width as f32, height as f32))
        .extent(extent)
        .checker(false)
        .show(ui);
}
