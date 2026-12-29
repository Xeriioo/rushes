//! What is drawn over a film: bars, line of time, menus, what comes next.

use gpui::prelude::*;
use gpui::{AnyElement, Context, IntoElement, MouseButton, SharedString, Window, div, px};
use library::sheet;
use library::text::clock;
use player::TrackKind;
use ui::anim::use_spring;
use ui::spring::Tune;
use ui::theme::{Type, over};
use ui::{Button, Look, Segments, art, icon};

use super::Screen;
use super::film::{JUMP, Menu, Playing, SPEEDS, Search, Subtitle, heading};
use crate::data::language;
use crate::i18n::tr;
use crate::layout::{self, FRAME_W, PLAYER_BOTTOM, PLAYER_MENU, PLAYER_SIDE, PLAYER_SKIP, PLAYER_TOP};
use crate::state::View;

/// Tallest list of tracks, from the bottom of the window.
/// Row of the menu of the tracks.
const ROW_H: f32 = 38.;
const MENU_ROOM: f32 = 120.;

/// Subtitles offered at most after a search: the best ones come first.
const FOUND: usize = 6;

type Click = fn(&mut Screen, &mut Window, &mut Context<Screen>);

/// A line of the menu of tracks.
struct Row {
    name: String,
    on: bool,
    pick: Pick,
}

#[derive(Clone)]
enum Pick {
    Audio(usize),
    Subtitle(Subtitle),
    /// Look for others, or take one that was found.
    Search,
    Take(usize),
    Nothing,
}

impl Screen {
    pub(super) fn player_controls(&self, window: &mut Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        let p = self.playing.as_ref()?;
        let f = self.motion.frame;
        let shown = p.controls.alpha();
        let notice = self.waiting_text(p);
        if shown < 0.01 && notice.is_none() {
            return None;
        }
        let whole = || div().absolute().inset_0().text_color(over::text());
        // The words that say why nothing moves stay when the rest leaves.
        let notice = notice.map(|text| {
            let top = PLAYER_TOP + 11.;
            whole().child(div().absolute().right(px(PLAYER_SIDE + 13.)).top(px(top)).medium(16.).child(text))
        });
        if shown < 0.01 {
            return notice.map(IntoElement::into_any_element);
        }
        // They come in once the picture is nearly there.
        let enter = if cx.reduce_motion() { 1. } else { p.born.at(1, 900, 900) };
        let b = layout::timeline(f);
        let rise = 26. * (1. - enter);
        let mut line = b;
        line.y += rise;
        let top = div()
            .absolute()
            .left(px(PLAYER_SIDE))
            .top(px(PLAYER_TOP))
            .flex()
            .items_center()
            .gap(px(8.))
            .child(self.control("close", "left", tr("Retour", "Back"), false, |s, w, cx| s.quit_film(w, cx), cx))
            .child(div().medium(16.).max_w(px(f.w * 0.6)).truncate().child(heading(&p.what)));
        let low = whole()
            .opacity(enter)
            .child(p.line.line(line, p.share(), cx.reduce_motion()))
            .child(self.bar_of_player(p, rise, window, cx));
        let reel = (self.state.view == View::Play).then(|| self.reel(p, window, cx)).flatten();
        let all = whole()
            .opacity(shown)
            .child(top)
            .child(low)
            .children(reel)
            .children(self.skip(p, cx))
            .children(self.menu(p, window, cx));
        Some(div().absolute().inset_0().children(notice).child(all).into_any_element())
    }

    fn waiting_text(&self, p: &Playing) -> Option<&'static str> {
        (p.waiting && self.state.view == View::Play).then(|| match p.local() || !self.offline {
            true => tr("Chargement", "Loading"),
            false => tr("Silo ne répond pas", "Silo does not answer"),
        })
    }

    fn control(
        &self,
        id: &'static str,
        icon: &'static str,
        name: &str,
        on: bool,
        run: Click,
        cx: &mut Context<Self>,
    ) -> Button {
        Button::new(id, Look::Clear).icon(icon).name(name.to_owned()).on(on).on_click(cx.listener(
            move |this, _, window, cx| {
                // Space is for the film, not for the last button.
                window.focus(&this.focus, cx);
                run(this, window, cx);
            },
        ))
    }

    fn bar_of_player(
        &self,
        p: &Playing,
        rise: f32,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let position = p.line.held().map_or(p.position(), |share| f64::from(share) * p.duration());
        let time = format!("{} / {}", clock(position as f32), clock(p.duration() as f32));
        let (play, name) = if p.on { ("pause", tr("Pause", "Pause")) } else { ("play", tr("Lecture", "Play")) };
        let strip = match self.state.strip {
            s if s.count == 0 || s.people => None,
            _ if p.what.episode.is_some() => Some(tr("Épisodes", "Episodes")),
            _ => Some(tr("Scènes", "Scenes")),
        };
        let sound = if p.mute { "mute" } else { "vol" };
        let full = if window.is_fullscreen() { tr("Fenêtre", "Window") } else { tr("Plein écran", "Full screen") };
        let tracks = tr("Audio et sous-titres", "Audio and subtitles");
        div()
            .absolute()
            .left(px(PLAYER_SIDE))
            .right(px(PLAYER_SIDE))
            .bottom(px(PLAYER_BOTTOM - rise))
            .flex()
            .items_center()
            .gap(px(4.))
            .child(self.control("toggle", play, name, false, |s, w, cx| s.toggle_play(w, cx), cx))
            .child(self.control(
                "back-10",
                "back",
                tr("Reculer de 10 s", "Back 10 s"),
                false,
                |s, _, cx| s.jump(-JUMP, cx),
                cx,
            ))
            .child(self.control(
                "on-10",
                "fwd",
                tr("Avancer de 10 s", "Forward 10 s"),
                false,
                |s, _, cx| s.jump(JUMP, cx),
                cx,
            ))
            .child(div().ml(px(10.)).mono(13.).child(time))
            .child(div().flex_1())
            .children(
                strip.map(|name| self.control("strip", "grid", name, false, |s, _, cx| s.show_scenes(true, cx), cx)),
            )
            .child(self.control(
                "tracks",
                "cc",
                tracks,
                p.menu == Some(Menu::Tracks),
                |s, _, cx| s.toggle_menu(Menu::Tracks, cx),
                cx,
            ))
            .child(self.control(
                "facts",
                "info",
                "Image",
                p.menu == Some(Menu::Facts),
                |s, _, cx| s.toggle_menu(Menu::Facts, cx),
                cx,
            ))
            .child(self.control("sound", sound, tr("Son", "Sound"), false, |s, _, cx| s.toggle_mute(cx), cx))
            .child(self.control("full", "max", full, false, |s, w, cx| s.toggle_full(w, cx), cx))
    }

    /// The images of the film around the pointer.
    fn reel(&self, p: &Playing, window: &mut Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        let shown = p.line.shown();
        if shown < 0.01 || p.duration() <= 0. {
            return None;
        }
        let b = layout::timeline(self.motion.frame);
        let at = p.line.pointed(b);
        let seconds = f64::from(at) * p.duration();
        let scenes = if p.what.episode.is_some() { &[][..] } else { &self.page.sheet.scenes };
        let tiles = p.tiles.as_ref().filter(|t| t.thumbnail_count > 0 && t.interval_ms > 0);
        // Which image is under the pointer, how far in it, and how to find the others.
        let (first, sub, count) = match tiles {
            Some(tiles) => {
                let n = (seconds * 1000. / f64::from(tiles.interval_ms)).min(f64::from(tiles.thumbnail_count) - 0.001);
                (n as i32, (n.fract() - 0.5) as f32, tiles.thumbnail_count as i32)
            }
            None => (scenes.iter().rposition(|s| s.at <= at).unwrap_or(0) as i32, 0., scenes.len() as i32),
        };
        let height = match tiles {
            Some(t) if t.thumbnail_width > 0 => FRAME_W * t.thumbnail_height as f32 / t.thumbnail_width as f32,
            _ => FRAME_W / self.aspect(),
        };
        let bottom = b.y + b.h / 2. - 33.;
        let center = p.line.center(b);
        let image = |n: i32, window: &Window, cx: &mut Context<Self>| {
            let art = match tiles {
                Some(tiles) => sheet::tile(tiles, n as u32)?,
                None => scenes.get(n as usize)?.image.clone(),
            };
            art::get(&art, FRAME_W, height, window, cx)
        };
        let mut images = Vec::new();
        for frame in p.line.frames(sub) {
            let n = first + frame.step;
            if !(0..count).contains(&n) {
                continue;
            }
            let Some(image) = image(n, window, cx) else { continue };
            let (w, h) = (FRAME_W * frame.scale, height * frame.scale);
            images.push(
                div()
                    .absolute()
                    .left(px(center + frame.x - w / 2.))
                    .top(px(bottom - h + frame.rise))
                    .w(px(w))
                    .h(px(h))
                    .opacity(frame.opacity)
                    .child(art::cover(Some(image), 12. * frame.scale, &ui::Theme::dark())),
            );
        }
        let time = div()
            .absolute()
            .left(px(center - FRAME_W / 2.))
            .w(px(FRAME_W))
            .top(px(bottom + 6.))
            .flex()
            .justify_center()
            .mono(13.)
            .opacity(shown)
            .child(clock(seconds as f32));
        Some(div().absolute().inset_0().children(images).child(time).into_any_element())
    }

    fn skip(&self, p: &Playing, cx: &mut Context<Self>) -> Option<impl IntoElement + use<>> {
        let (name, to) = p.skippable().filter(|_| p.menu.is_none())?;
        let button = Button::new("skip", Look::White).label(name).on_click(cx.listener(move |this, _, window, cx| {
            window.focus(&this.focus, cx);
            this.seek(to, cx);
        }));
        Some(div().absolute().right(px(PLAYER_SIDE + 10.)).bottom(px(PLAYER_SKIP)).child(button))
    }

    fn menu(&self, p: &Playing, window: &mut Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        let open = use_spring("player-menu", if p.menu.is_some() { 1. } else { 0. }, Tune::PANEL, window, cx);
        if open < 0.02 {
            return None;
        }
        let (width, body) = match p.drawn {
            Menu::Tracks => (300., self.tracks_menu(p, cx)),
            Menu::Facts => (380., facts_menu(p)),
        };
        let panel = div()
            .id("player-menu")
            .absolute()
            .right(px(PLAYER_SIDE + 2.))
            .bottom(px(PLAYER_MENU - 8. * (1. - open)))
            .w(px(width))
            .max_h(px((self.motion.frame.h - PLAYER_MENU - MENU_ROOM).max(160.)))
            .overflow_y_scroll()
            .track_scroll(&p.menu_scroll)
            .p(px(8.))
            .rounded(px(18.))
            .bg(over::panel())
            .border_1()
            .border_color(over::line())
            .opacity(open.clamp(0., 1.))
            .occlude()
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_scroll(|_, _, cx| cx.stop_propagation())
            .child(body);
        Some(panel.into_any_element())
    }

    fn pick(&mut self, pick: Pick, cx: &mut Context<Self>) {
        match pick {
            Pick::Audio(k) => self.choose_audio(k, cx),
            Pick::Subtitle(s) => self.choose_subtitle(s, cx),
            Pick::Search => self.search_subtitles(cx),
            Pick::Take(k) => self.take_subtitles(k, cx),
            Pick::Nothing => {}
        }
    }

    /// The arrows and Enter in the menu of the tracks. Returns whether it is open.
    pub(super) fn menu_key(&mut self, key: &str, cx: &mut Context<Self>) -> bool {
        let Some(p) = self.playing.as_mut().filter(|p| p.menu == Some(Menu::Tracks)) else { return false };
        let mut rows = audio_rows(p);
        rows.append(&mut subtitle_rows(p));
        let last = rows.len().saturating_sub(1);
        p.row = match (key, p.row) {
            ("down", at) => Some(at.map_or(0, |k| (k + 1).min(last))),
            ("up", at) => Some(at.map_or(last, |k| k.saturating_sub(1))),
            (_, at) => at,
        };
        if let Some(k) = p.row {
            // In the middle of the menu, as far as it can be.
            let room = p.menu_scroll.bounds().size.height;
            let most = p.menu_scroll.max_offset().y;
            let to = (px(ROW_H) * (k as f32 + 1.) - room / 2.).clamp(px(0.), most.max(px(0.)));
            p.menu_scroll.set_offset(gpui::point(px(0.), -to));
            if key == "enter"
                && let Some(row) = rows.into_iter().nth(k)
            {
                self.pick(row.pick, cx);
            }
        }
        cx.notify();
        true
    }

    fn tracks_menu(&self, p: &Playing, cx: &mut Context<Self>) -> AnyElement {
        let head = |text: &str| {
            div().pt(px(8.)).pb(px(2.)).px(px(12.)).body(13.).text_color(over::muted()).child(text.to_owned())
        };
        let hot = p.row;
        let rows = |id: &'static str, first: usize, rows: Vec<Row>, cx: &mut Context<Self>| {
            let lines = rows.into_iter().enumerate().map(move |(i, row)| {
                let pick = row.pick;
                div()
                    .id((id, i))
                    .role(gpui::accesskit::Role::RadioButton)
                    .aria_label(row.name.clone())
                    .h(px(ROW_H))
                    .px(px(12.))
                    .flex()
                    .items_center()
                    .gap(px(10.))
                    .rounded(px(10.))
                    .medium(14.5)
                    .cursor_pointer()
                    .hover(|s| s.bg(over::row_hover()))
                    .when(hot == Some(first + i), |d| d.bg(over::row_hover()))
                    .child(div().flex_1().min_w_0().truncate().child(row.name))
                    .children(row.on.then(|| icon("check", 16., over::text())))
                    .on_click(cx.listener(move |this, _, _, cx| this.pick(pick.clone(), cx)))
            });
            div().children(lines.collect::<Vec<_>>())
        };
        let (audio, subtitles) = (audio_rows(p), subtitle_rows(p));
        let heard = audio.len();
        let screen = cx.entity().downgrade();
        let speeds = SPEEDS.map(|(_, fr, en)| SharedString::from(tr(fr, en).to_owned()));
        let speeds = Segments::new("speed", speeds, p.speed, move |k, _, cx| {
            _ = screen.update(cx, |this, cx| this.set_speed(k, cx));
        });
        div()
            .when(!audio.is_empty(), |d| d.child(head("Audio")).child(rows("audio", 0, audio, cx)))
            .child(head(tr("Sous-titres", "Subtitles")))
            .child(rows("subtitle", heard, subtitles, cx))
            .child(head(tr("Vitesse", "Speed")))
            .child(div().flex().mt(px(4.)).mx(px(8.)).mb(px(8.)).child(speeds.over_film()))
            .into_any_element()
    }

    /// Next to the end of a film: what comes after it.
    pub(super) fn next_block(&self, cx: &mut Context<Self>) -> Option<impl IntoElement + use<>> {
        let opacity = self.motion.next.alpha();
        let next = self.next.as_ref().filter(|_| opacity > 0.02)?;
        let b = layout::next_block(self.motion.frame);
        let soon = match next.left() {
            Some(s) => format!("{} {s} s", tr("À voir ensuite, dans", "Up next, in")),
            None => tr("À voir ensuite", "Up next").to_owned(),
        };
        let watch = Button::new("next", Look::White).icon("play").label(tr("Regarder", "Watch"));
        let again = Button::new("again", Look::Dark).label(tr("Revoir la fin", "See the end"));
        Some(
            div()
                .absolute()
                .left(px(b.x))
                .top(px(b.y))
                .w(px(b.w))
                .opacity(opacity)
                .text_color(over::text())
                .child(div().body(15.).text_color(over::faint()).child(soon))
                .child(
                    div()
                        .mt(px(2.))
                        .heading(38., "Geist T35")
                        .line_height(px(44.))
                        .line_clamp(3)
                        .child(next.name.clone()),
                )
                .child(
                    div()
                        .mt(px(10.))
                        .mb(px(22.))
                        .body(15.5)
                        .line_height(px(23.25))
                        .text_color(over::soft())
                        .line_clamp(5)
                        .text_ellipsis()
                        .child(next.text.clone()),
                )
                .child(
                    div()
                        .flex()
                        .gap(px(8.))
                        .child(watch.on_click(cx.listener(|this, _, window, cx| this.play_next(window, cx))))
                        .child(again.on_click(cx.listener(|this, _, window, cx| {
                            window.focus(&this.focus, cx);
                            this.see_the_end(cx);
                        }))),
                ),
        )
    }

    /// The card that is becoming the picture.
    pub(super) fn flying_card(&self, window: &Window, cx: &Context<Self>) -> Option<impl IntoElement + use<>> {
        let flight = self.flight.as_ref()?;
        let [x, y, w, h, r] = [0, 1, 2, 3, 4].map(|i| flight.at[i].get());
        let image = art::get(&flight.art, layout::CARD_W, layout::CARD_H, window, cx)?;
        Some(
            div()
                .absolute()
                .left(px(x))
                .top(px(y))
                .w(px(w.max(1.)))
                .h(px(h.max(1.)))
                .opacity(flight.opacity())
                .child(art::cover(Some(image), r.max(0.), &ui::Theme::dark())),
        )
    }
}

/// `Français, forcés`. Two tracks with the same name also say their title, or their number.
fn names(tracks: Vec<(Option<&str>, Option<&str>, Vec<&str>)>) -> Vec<String> {
    let known = |text: &Option<&str>| text.filter(|t| !t.is_empty() && *t != "und").map(str::to_owned);
    let base = |(spoken, title, flags): &(Option<&str>, Option<&str>, Vec<&str>)| {
        let name = known(spoken).map(|l| language(&l)).or_else(|| known(title));
        name.map(|name| {
            capital(&[name].into_iter().chain(flags.iter().map(|f| (*f).to_owned())).collect::<Vec<_>>().join(", "))
        })
    };
    let bases: Vec<Option<String>> = tracks.iter().map(base).collect();
    let mut found: Vec<String> = Vec::new();
    for (i, (track, name)) in tracks.iter().zip(&bases).enumerate() {
        let twice = bases.iter().filter(|b| *b == name).count() > 1;
        let title = known(&track.1).filter(|t| twice && name.as_ref() != Some(t));
        let mut text = match (name, title) {
            (Some(name), Some(title)) => format!("{name}, {title}"),
            (Some(name), None) => name.clone(),
            (None, _) => format!("{} {}", tr("Piste", "Track"), i + 1),
        };
        if found.contains(&text) {
            text = format!("{text} {}", i + 1);
        }
        found.push(text);
    }
    found
}

fn capital(text: &str) -> String {
    let mut letters = text.chars();
    letters.next().map_or_else(String::new, |first| first.to_uppercase().chain(letters).collect())
}

fn audio_rows(p: &Playing) -> Vec<Row> {
    let silo = p.detail.as_ref().and_then(|d| d.versions.first()).map(|v| &v.audio_tracks).filter(|t| !t.is_empty());
    let tracks = match silo {
        Some(tracks) => tracks
            .iter()
            .map(|t| (t.language.as_deref(), t.title.as_deref().or(t.embedded_title.as_deref()), vec![]))
            .collect(),
        None => p.tracks_of(TrackKind::Audio).map(|t| (t.lang.as_deref(), t.title.as_deref(), vec![])).collect(),
    };
    let current = p.audio.unwrap_or(0);
    let row = |(k, name)| Row { name, on: k == current, pick: Pick::Audio(k) };
    names(tracks).into_iter().enumerate().map(row).collect()
}

fn subtitle_rows(p: &Playing) -> Vec<Row> {
    let flags = |forced: bool, impaired: bool| {
        let forced = forced.then(|| tr("forcés", "forced"));
        forced.into_iter().chain(impaired.then(|| tr("malentendants", "SDH"))).collect::<Vec<_>>()
    };
    let (tracks, picks): (Vec<_>, Vec<Subtitle>) = if p.local() {
        let tracks = p.tracks_of(TrackKind::Subtitle);
        let row = |t: &'_ player::Track| Subtitle::File(t.id);
        let named = p.tracks_of(TrackKind::Subtitle);
        (
            named.map(|t| (t.lang.as_deref(), t.title.as_deref(), flags(t.forced, false))).collect(),
            tracks.map(row).collect(),
        )
    } else {
        let playable = || p.inventory().iter().filter(|t| !t.unplayable);
        (
            playable()
                .map(|t| (t.language.as_deref(), t.label.as_deref(), flags(t.forced, t.hearing_impaired)))
                .collect(),
            playable().map(|t| Subtitle::Silo(t.track_id.clone())).collect(),
        )
    };
    let mut rows = vec![Row {
        name: tr("Aucun", "None").to_owned(),
        on: p.subtitle == Subtitle::Nothing,
        pick: Pick::Subtitle(Subtitle::Nothing),
    }];
    let line = |(name, pick): (String, Subtitle)| Row { name, on: pick == p.subtitle, pick: Pick::Subtitle(pick) };
    rows.extend(names(tracks).into_iter().zip(picks).map(line));
    if !p.local() && p.load.is_some() {
        rows.extend(search_rows(&p.search));
    }
    rows
}

/// Not drawn in the design: not approved yet.
fn search_rows(search: &Search) -> Vec<Row> {
    let row = |name: &str, pick| Row { name: name.to_owned(), on: false, pick };
    match search {
        Search::No => vec![row(tr("En chercher d’autres", "Find more"), Pick::Search)],
        Search::Asked | Search::Taken(_) => vec![row(tr("Recherche…", "Searching…"), Pick::Nothing)],
        Search::Found(found) if found.is_empty() => vec![row(tr("Rien trouvé", "Nothing found"), Pick::Nothing)],
        Search::Found(found) => {
            found.iter().take(FOUND).enumerate().map(|(k, s)| row(&s.release_name, Pick::Take(k))).collect()
        }
    }
}

/// What is really displayed, and where it comes from.
fn facts_menu(p: &Playing) -> AnyElement {
    let s = &p.stats;
    let video = p.tracks_of(TrackKind::Video).next();
    let source = p.load.as_ref().map(|l| &l.source);
    let width = source.and_then(|s| s.width).or(s.width.and_then(|w| u32::try_from(w).ok()));
    let height = source.and_then(|s| s.height).or(s.height.and_then(|h| u32::try_from(h).ok()));
    let codec = source.and_then(|s| s.video_codec.clone()).or_else(|| video?.codec.clone());
    let range = source.and_then(|s| s.dynamic_range.as_deref()).or(match s.gamma.as_deref() {
        Some("pq") => Some("hdr10"),
        Some("hlg") => Some("hlg"),
        _ => None,
    });
    let file = [
        width.zip(height).map(|(w, h)| resolution(w, h)),
        codec.map(|c| codec_name(&c)),
        range.and_then(range_name).map(str::to_owned),
    ];
    let file = file.into_iter().flatten().collect::<Vec<_>>().join(", ");
    let rate = s.container_fps.filter(|f| *f > 0.).map(|f| {
        let near = if (f - f.round()).abs() < 0.03 { format!("{f:.0}") } else { format!("{f:.2}") };
        let near = if crate::i18n::french() { near.replace('.', ",") } else { near };
        format!("{near} {}", tr("images/s", "fps"))
    });
    let lost = s.dropped_output.unwrap_or(0) + s.dropped_decoder.unwrap_or(0);
    let from = match (p.local(), p.converted()) {
        (true, _) => tr("Ce PC", "This PC"),
        (_, false) => tr("Silo, sans conversion", "Silo, original"),
        (_, true) => tr("Silo, converti", "Silo, converted"),
    };
    let rows = [
        (tr("Fichier", "File"), file),
        // Rushes gives the screen a standard picture: wider ones are brought back to it.
        (tr("À l’écran", "On screen"), "SDR".to_owned()),
        (tr("Cadence", "Frame rate"), rate.unwrap_or_default()),
        (tr("Images perdues", "Lost frames"), lost.to_string()),
        (tr("Vient de", "Source"), from.to_owned()),
    ];
    let line = |(name, value): (&str, String)| {
        div()
            .px(px(12.))
            .py(px(9.))
            .flex()
            .justify_between()
            .gap(px(20.))
            .body(14.)
            .child(div().flex_none().text_color(over::muted()).child(name.to_owned()))
            .child(div().min_w_0().truncate().child(value))
    };
    div().children(rows.into_iter().filter(|(_, value)| !value.is_empty()).map(line)).into_any_element()
}

fn resolution(width: u32, height: u32) -> String {
    match (width, height) {
        (w, h) if w > 3000 || h > 1600 => "4K".into(),
        (w, h) if w > 2200 || h > 1200 => "1440p".into(),
        (w, h) if w > 1500 || h > 800 => "1080p".into(),
        (w, h) if w > 1000 || h > 600 => "720p".into(),
        (_, h) => format!("{h}p"),
    }
}

fn codec_name(codec: &str) -> String {
    match codec.to_ascii_lowercase().as_str() {
        "h264" | "avc" => "H.264".into(),
        "hevc" | "h265" => "HEVC".into(),
        "mpeg2video" => "MPEG-2".into(),
        "mpeg4" => "MPEG-4".into(),
        other => other.to_uppercase(),
    }
}

fn range_name(range: &str) -> Option<&'static str> {
    match range.to_ascii_lowercase().as_str() {
        "hdr10" | "hdr" => Some("HDR10"),
        "hdr10_plus" | "hdr10+" | "hdr10plus" => Some("HDR10+"),
        "hlg" => Some("HLG"),
        r if r.starts_with("dolby_vision") || r.starts_with("dv") => Some("Dolby Vision"),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tracks_are_told_apart() {
        crate::i18n::set_french(true);
        let named = names(vec![
            (Some("fre"), Some("VFF"), vec![]),
            (Some("fra"), Some("VFQ"), vec![]),
            (Some("eng"), Some("Original"), vec![]),
            (Some("und"), None, vec![]),
            (Some("eng"), None, vec!["forcés"]),
        ]);
        assert_eq!(named, ["Français, VFF", "Français, VFQ", "Anglais", "Piste 4", "Anglais, forcés"]);
    }

    #[test]
    fn a_wide_film_keeps_the_name_of_its_format() {
        assert_eq!(
            (resolution(3840, 1600), resolution(1920, 800), resolution(1280, 534)),
            ("4K".into(), "1080p".into(), "720p".into())
        );
    }
}
