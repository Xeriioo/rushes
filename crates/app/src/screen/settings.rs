//! The settings: a list of sections on the left, their lines on the right. Each one acts at once.

use std::collections::HashMap;
use std::time::Instant;

use gpui::prelude::*;
use gpui::{AnyElement, Context, SharedString, Task, Window, div, px};
use player::{AudioDevice, Player, PlayerConfig};
use serde_json::Value;
use silo::settings::{AUDIO_LANGUAGE, SUBTITLE_MODE};
use silo::types::EffectiveSettingValue;
use ui::anim::{Entrance, use_spring};
use ui::controls::text_width;
use ui::spring::Tune;
use ui::theme::{MONO, SANS, Type, over, theme};
use ui::{Button, Look, Segments, Theme, Toggle};

use super::Screen;
use super::hello::{Step, host};
use crate::data::{capital, language};
use crate::i18n::tr;
use crate::layout::{LEFT, SETTINGS_LEFT, SETTINGS_ROW, SETTINGS_TAB, SETTINGS_W};
use crate::settings::{NEXT, Settings, Show};

const SECTIONS: [(&str, &str); 7] = [
    ("Lecture", "Playback"),
    ("Image", "Picture"),
    ("Son", "Sound"),
    ("Sous-titres", "Subtitles"),
    ("Compte", "Account"),
    ("Apparence", "Appearance"),
    ("Raccourcis", "Shortcuts"),
];
pub(super) const SOUND: usize = 2;
pub(crate) const SUBTITLES: usize = 3;
/// Longest choice shown on one line.
const CHOICE_W: f32 = 520.;

/// What the settings page needs besides the settings themselves.
pub(super) struct Page {
    /// Writes one after the other: an old one must not land last.
    saving: Task<()>,
    /// Outputs of the sound, once read.
    outputs: Vec<AudioDevice>,
    /// Changes on their way to the server, and what is wanted in the end. What it says meanwhile is older.
    pub habits: HashMap<&'static str, Value>,
    /// When the last of them ended.
    sent: Option<Instant>,
    pub entered: Entrance,
}

impl Default for Page {
    fn default() -> Self {
        Self {
            saving: Task::ready(()),
            outputs: Vec::new(),
            habits: HashMap::new(),
            sent: None,
            entered: Entrance::now(),
        }
    }
}

#[cfg(test)]
impl Page {
    pub fn settled(&self) -> bool {
        self.habits.is_empty()
    }
}

struct Line {
    name: SharedString,
    note: Option<SharedString>,
    control: Option<AnyElement>,
}

type Change = fn(&mut Settings, usize);

/// Takes a habit as the server writes it. What is not known here changes nothing.
fn apply_habit(settings: &mut Settings, key: &str, value: &Value) {
    match key {
        // Two names of the language the film was made in.
        AUDIO_LANGUAGE => {
            let code = value.as_str().filter(|code| !matches!(*code, "" | "original" | "x-silo-original"));
            settings.audio = code.map(str::to_owned);
        }
        SUBTITLE_MODE => settings.subtitles = value.as_str().and_then(Show::from_mode).unwrap_or(settings.subtitles),
        _ => {}
    }
}

fn habit(settings: &Settings, key: &str) -> Value {
    match key {
        AUDIO_LANGUAGE => settings.audio.clone().into(),
        _ => settings.subtitles.mode().into(),
    }
}

impl Screen {
    /// Makes the window look as the settings say.
    pub(super) fn dress(&self, window: &mut Window, cx: &mut Context<Self>) {
        cx.set_global(if self.settings.light { Theme::light() } else { Theme::dark() });
        cx.set_reduce_motion(self.settings.reduced);
        window.set_zoom(self.settings.zoom(), cx);
    }

    /// Changes the settings: what they decide follows, and they are written.
    pub(super) fn set(&mut self, change: impl FnOnce(&mut Settings), window: &mut Window, cx: &mut Context<Self>) {
        change(&mut self.settings);
        self.dress(window, cx);
        self.state.fill = self.settings.fill;
        self.save_settings(cx);
        self.changed(cx);
    }

    fn save_settings(&mut self, cx: &mut Context<Self>) {
        let Some(file) = self.backend.as_ref().map(|b| b.settings_file()) else { return };
        let settings = self.settings.clone();
        let before = std::mem::replace(&mut self.settings_page.saving, Task::ready(()));
        self.settings_page.saving = cx.background_executor().spawn(async move {
            before.await;
            if let Err(error) = settings.save(&file) {
                log::error!("the settings cannot be written: {error}");
            }
        });
    }

    pub(super) fn open_section(&mut self, section: usize, cx: &mut Context<Self>) {
        self.state.section = section.min(SECTIONS.len() - 1);
        self.state.sy = 0.;
        self.settings_page.entered = Entrance::now();
        if self.state.section == SOUND {
            self.read_outputs(cx);
        }
        self.changed(cx);
    }

    fn read_outputs(&mut self, cx: &mut Context<Self>) {
        let read = cx.background_executor().spawn(async {
            let (player, _events) = Player::new(PlayerConfig::default(), player::Backend::Headless)?;
            player.outputs().list()
        });
        cx.spawn(async move |this, cx| match read.await {
            Ok(outputs) => {
                _ = this.update(cx, |this, cx| {
                    this.settings_page.outputs = usable(outputs);
                    cx.notify();
                });
            }
            Err(error) => log::warn!("the outputs of the sound are unknown: {error}"),
        })
        .detach();
    }

    /// The habits the server keeps for this profile. They are the same on every device.
    pub(super) fn hear_habits(&mut self, asked: Instant, habits: &[EffectiveSettingValue], cx: &mut Context<Self>) {
        // Read before a change made here: the older of the two.
        if !self.settings_page.habits.is_empty() || self.settings_page.sent.is_some_and(|sent| asked < sent) {
            return;
        }
        let before = self.settings.clone();
        for habit in habits {
            apply_habit(&mut self.settings, &habit.key, &habit.value);
        }
        if self.settings != before {
            self.save_settings(cx);
            cx.notify();
        }
    }

    /// Changes a habit, here and on the server. It is put back when the server did not take it.
    fn set_habit(&mut self, key: &'static str, value: Value, window: &mut Window, cx: &mut Context<Self>) {
        let before = habit(&self.settings, key);
        self.set(|s| apply_habit(s, key, &value), window, cx);
        if self.client().is_none() {
            return;
        }
        // One at a time: the last choice must be the last to arrive.
        if self.settings_page.habits.insert(key, value.clone()).is_none() {
            self.send_habit(key, value, before, window, cx);
        }
    }

    /// `known` is what the server has.
    fn send_habit(
        &mut self,
        key: &'static str,
        value: Value,
        known: Value,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some((client, backend)) = self.client().zip(self.backend.as_ref()) else { return };
        let (viewer, body) = (self.viewer, value.clone());
        let sent = backend.run(async move { client.set_setting(key, body).await });
        cx.spawn_in(window, async move |this, cx| {
            let sent = sent.await;
            _ = this.update_in(cx, |this, window, cx| {
                if this.viewer != viewer {
                    return;
                }
                this.settings_page.sent = Some(Instant::now());
                let wanted = this.settings_page.habits.remove(key).unwrap_or_else(|| value.clone());
                let taken = !matches!(sent, Some(Err(_)));
                if wanted != value {
                    this.settings_page.habits.insert(key, wanted.clone());
                    return this.send_habit(key, wanted, if taken { value } else { known }, window, cx);
                }
                if let Some(Err(error)) = sent {
                    log::warn!("a habit was not kept: {error}");
                    this.set(|s| apply_habit(s, key, &known), window, cx);
                    this.complain(tr("Silo n’a pas enregistré. Réessaie.", "Silo did not save it. Try again."), cx);
                }
            });
        })
        .detach();
    }

    // ---- drawing -------------------------------------------------------------------------

    /// Height of the open section, in the page.
    pub(super) fn settings_height(&self) -> f32 {
        let lines = match self.state.section {
            0 | SUBTITLES => 4,
            1 => 1,
            SOUND => 3 + if self.outputs_fit() { 1 } else { self.settings_page.outputs.len() + 2 },
            4 => 2,
            5 => 3,
            _ => SHORTCUTS.len(),
        };
        let nav = 30. + SETTINGS_TAB * SECTIONS.len() as f32;
        nav.max(24. + SETTINGS_ROW * lines as f32) + 24.
    }

    pub(super) fn settings(&self, opacity: f32, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let t = theme(cx);
        let here = self.state.section;
        let at = use_spring("settings-at", here as f32 * SETTINGS_TAB, Tune::NAV, window, cx);
        let nav = div()
            .absolute()
            .left_0()
            .top(px(30.))
            .w(px(200.))
            .child(div().absolute().top(px(at)).w_full().h(px(SETTINGS_TAB)).rounded(px(11.)).bg(t.tile))
            .children(SECTIONS.iter().enumerate().map(|(i, &(fr, en))| {
                div()
                    .id(("section", i))
                    .debug_selector(|| format!("section-{i}"))
                    .role(gpui::accesskit::Role::Tab)
                    .aria_label(tr(fr, en).to_owned())
                    .tab_index(0)
                    .relative()
                    .h(px(SETTINGS_TAB))
                    .px(px(14.))
                    .flex()
                    .items_center()
                    .rounded(px(11.))
                    .medium(14.5)
                    .text_color(if i == here { t.fg } else { t.muted })
                    .cursor_pointer()
                    .hover(|s| s.text_color(t.fg))
                    .focus_visible(|s| s.border_1().border_color(t.muted))
                    .child(tr(fr, en).to_owned())
                    .on_click(cx.listener(move |this, _, _, cx| this.open_section(i, cx)))
            }));
        let lines = self.lines(cx);
        let (last, reduced) = (lines.len().saturating_sub(1), cx.reduce_motion());
        let width = (self.motion.frame.content() - SETTINGS_LEFT).min(SETTINGS_W);
        let lines = lines.into_iter().enumerate().map(|(i, line)| {
            let e = if reduced { 1. } else { self.settings_page.entered.at(i, 30, 440) };
            div()
                .absolute()
                .top(px(SETTINGS_ROW * i as f32 + 12. * (1. - e)))
                .w_full()
                .h(px(SETTINGS_ROW))
                .opacity(e)
                .flex()
                .items_center()
                .gap(px(20.))
                .when(i < last, |d| d.border_b_1().border_color(t.line))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .child(div().body(15.).text_color(t.fg).truncate().child(line.name))
                        .children(line.note.map(|note| div().body(13.5).text_color(t.muted).truncate().child(note))),
                )
                .children(line.control)
        });
        div()
            .absolute()
            .left(px(LEFT))
            .top(px(-self.motion.sy.get()))
            .opacity(opacity)
            .child(nav)
            .child(
                div().absolute().left(px(SETTINGS_LEFT)).top(px(24.)).w(px(width)).children(lines.collect::<Vec<_>>()),
            )
            .into_any_element()
    }

    fn lines(&self, cx: &mut Context<Self>) -> Vec<Line> {
        let s = &self.settings;
        let line =
            |name: &'static str, control: AnyElement| Line { name: name.into(), note: None, control: Some(control) };
        match self.state.section {
            0 => {
                let next = [tr("Attendre", "Wait"), "5 s", "10 s"];
                let at = NEXT.iter().position(|n| *n == s.next).unwrap_or(2);
                let animate = tr("Animer l’image sur l’accueil", "Animate the picture on the home screen");
                vec![
                    self.toggle(
                        tr("Reprendre là où je me suis arrêté", "Resume where I left off"),
                        s.resume,
                        |s, on| {
                            s.resume = on > 0;
                        },
                        cx,
                    ),
                    self.toggle(
                        tr("Passer les génériques de début", "Skip intros"),
                        s.skip_intros,
                        |s, on| {
                            s.skip_intros = on > 0;
                        },
                        cx,
                    ),
                    line(
                        tr("Épisode suivant", "Next episode"),
                        self.choice("next", next, at, |s, k| s.next = NEXT[k.min(2)], cx),
                    ),
                    Line {
                        note: Some(
                            tr("Le film tourne sans le son derrière la page", "The film runs behind the page, silent")
                                .into(),
                        ),
                        ..self.toggle(animate, s.animate, |s, on| s.animate = on > 0, cx)
                    },
                ]
            }
            1 => {
                let bars = [tr("Garder", "Keep"), tr("Remplir", "Fill")];
                let choice = self.choice("bars", bars, s.fill as usize, |s, k| s.fill = k > 0, cx);
                vec![line(tr("Bandes noires", "Black bars"), choice)]
            }
            SOUND => self.sound_lines(cx),
            SUBTITLES => {
                let sizes = [tr("Petite", "Small"), tr("Moyenne", "Medium"), tr("Grande", "Large")];
                let backs = [tr("Aucun", "None"), tr("Noir", "Black")];
                let colors = [tr("Blanc", "White"), tr("Jaune", "Yellow")];
                let shows = [tr("Jamais", "Never"), tr("Si étranger", "If foreign"), tr("Toujours", "Always")];
                let show = Show::ALL.iter().position(|w| *w == s.subtitles).unwrap_or(1);
                let screen = cx.entity().downgrade();
                let shows = Segments::new("show", shows, show, move |k, window, cx| {
                    let show = Show::ALL[k.min(2)];
                    _ = screen.update(cx, |this, cx| {
                        this.set_habit(SUBTITLE_MODE, show.mode().into(), window, cx);
                    });
                });
                vec![
                    line(
                        tr("Taille", "Size"),
                        self.choice("sub-size", sizes, s.subtitle_size, |s, k| s.subtitle_size = k, cx),
                    ),
                    line(
                        tr("Fond", "Background"),
                        self.choice("sub-back", backs, s.subtitle_box as usize, |s, k| s.subtitle_box = k > 0, cx),
                    ),
                    line(
                        tr("Couleur", "Colour"),
                        self.choice(
                            "sub-color",
                            colors,
                            s.subtitle_yellow as usize,
                            |s, k| {
                                s.subtitle_yellow = k > 0;
                            },
                            cx,
                        ),
                    ),
                    line(tr("Afficher", "Show"), shows.into_any_element()),
                ]
            }
            4 => self.account_lines(cx),
            5 => {
                let themes = [tr("Sombre", "Dark"), tr("Clair", "Light")];
                let motion = [tr("Complètes", "Full"), tr("Réduites", "Reduced")];
                let sizes = ["90 %", "100 %", "115 %"];
                vec![
                    line(
                        tr("Thème", "Theme"),
                        self.choice("theme", themes, s.light as usize, |s, k| s.light = k > 0, cx),
                    ),
                    line(
                        tr("Animations", "Animations"),
                        self.choice("motion", motion, s.reduced as usize, |s, k| s.reduced = k > 0, cx),
                    ),
                    line(
                        tr("Taille de l’interface", "Interface size"),
                        self.choice("zoom", sizes, s.size, |s, k| s.size = k, cx),
                    ),
                ]
            }
            _ => shortcuts(cx),
        }
    }

    fn sound_lines(&self, cx: &mut Context<Self>) -> Vec<Line> {
        let s = &self.settings;
        let mut lines = self.output_lines(cx);
        let raw = tr("Envoyer le son tel quel à l’ampli", "Send the sound untouched to the amplifier");
        // The night mode needs the sound decoded: one or the other.
        lines.push(self.toggle(
            raw,
            s.passthrough,
            |s, on| {
                s.passthrough = on > 0;
                s.night &= !s.passthrough;
            },
            cx,
        ));
        lines.push(Line {
            note: Some(tr("Voix plus fortes, explosions plus douces", "Louder voices, softer explosions").into()),
            ..self.toggle(
                tr("Mode nuit", "Night mode"),
                s.night,
                |s, on| {
                    s.night = on > 0;
                    s.passthrough &= !s.night;
                },
                cx,
            )
        });
        let mine = tr("fr", "en");
        let mut codes: Vec<Option<String>> = vec![None, Some(mine.to_owned())];
        if let Some(chosen) = s.audio.as_ref().filter(|a| language(a) != language(mine)) {
            codes.push(Some(chosen.clone()));
        }
        let at = codes.iter().position(|c| c.as_deref().map(language) == s.audio.as_deref().map(language));
        let names: Vec<String> = codes
            .iter()
            .map(|c| c.as_ref().map_or_else(|| tr("Originale", "Original").to_owned(), |c| capital(&language(c))))
            .collect();
        let screen = cx.entity().downgrade();
        let choice = Segments::new("language", names, at.unwrap_or(0), move |k, window, cx| {
            let Some(code) = codes.get(k).cloned() else { return };
            _ = screen.update(cx, |this, cx| {
                this.set_habit(AUDIO_LANGUAGE, code.into(), window, cx);
            });
        });
        lines.push(Line {
            name: tr("Langue préférée", "Preferred language").into(),
            note: None,
            control: Some(choice.into_any_element()),
        });
        lines
    }

    fn outputs_fit(&self) -> bool {
        let letters: usize = self.settings_page.outputs.iter().map(|o| o.description.chars().count() + 4).sum();
        letters as f32 * 8. < CHOICE_W - 80.
    }

    /// On one line when the names are short, one under the other otherwise.
    fn output_lines(&self, cx: &mut Context<Self>) -> Vec<Line> {
        let outputs = &self.settings_page.outputs;
        let names = std::iter::once(SharedString::from(tr("Bureau", "Desktop")))
            .chain(outputs.iter().map(|o| SharedString::from(o.description.clone())));
        let codes = std::iter::once(None).chain(outputs.iter().map(|o| Some(o.name.clone())));
        let codes: Vec<Option<String>> = codes.collect();
        // What was chosen can be unplugged: the desktop decides meanwhile.
        let at = codes.iter().position(|c| *c == self.settings.output).unwrap_or(0);
        let name: SharedString = tr("Sortie", "Output").into();
        if self.outputs_fit() {
            let screen = cx.entity().downgrade();
            let choice = Segments::new("output", names, at, move |k, window, cx| {
                let output = codes.get(k).cloned().flatten();
                _ = screen.update(cx, |this, cx| this.set(|s| s.output = output, window, cx));
            });
            return vec![Line { name, note: None, control: Some(choice.into_any_element()) }];
        }
        let mut lines = vec![Line { name, note: None, control: None }];
        lines.extend(names.zip(codes).enumerate().map(|(k, (name, code))| {
            let pick =
                Button::new(("output", k), Look::Tile).small().icon("check").name(name.clone()).on(k == at).on_click(
                    cx.listener(move |this, _, window, cx| {
                        let output = code.clone();
                        this.set(|s| s.output = output, window, cx);
                    }),
                );
            Line { name, note: None, control: Some(pick.into_any_element()) }
        }));
        lines
    }

    fn account_lines(&self, cx: &mut Context<Self>) -> Vec<Line> {
        let account = self.backend.as_ref().and_then(|b| b.account.as_ref());
        let server = account.and_then(|a| silo::Url::parse(a.server.as_ref()?).ok());
        let Some(server) = server else {
            let connect = Button::new("connect", Look::Tile)
                .small()
                .label(tr("Se connecter", "Sign in"))
                .on_click(cx.listener(|this, _, window, cx| this.greet(Step::Server, window, cx)));
            let note = tr("Aucun serveur", "No server").into();
            return vec![Line { name: "Silo".into(), note: Some(note), control: Some(connect.into_any_element()) }];
        };
        let state = if self.offline { tr("Ne répond pas", "Not answering") } else { tr("Connecté", "Connected") };
        let leave = Button::new("sign-out", Look::Tile)
            .small()
            .label(tr("Se déconnecter", "Sign out"))
            .on_click(cx.listener(|this, _, window, cx| this.sign_out(window, cx)));
        let change = Button::new("change-profile", Look::Tile)
            .small()
            .label(tr("Changer", "Change"))
            .on_click(cx.listener(|this, _, window, cx| this.change_profile(window, cx)));
        let who = account.and_then(|a| a.profile.as_ref()).map(|p| p.name.clone()).unwrap_or_default();
        vec![
            Line { name: host(&server).into(), note: Some(state.into()), control: Some(leave.into_any_element()) },
            Line {
                name: tr("Profil", "Profile").into(),
                note: Some(who.into()),
                control: Some(change.into_any_element()),
            },
        ]
    }

    fn toggle(&self, name: &'static str, on: bool, change: Change, cx: &mut Context<Self>) -> Line {
        let screen = cx.entity().downgrade();
        let control = Toggle::new(name, name, on, move |on, window, cx| {
            _ = screen.update(cx, |this, cx| this.set(|s| change(s, on as usize), window, cx));
        });
        Line { name: name.into(), note: None, control: Some(control.into_any_element()) }
    }

    fn choice<const N: usize>(
        &self,
        id: &'static str,
        names: [&'static str; N],
        at: usize,
        change: Change,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let screen = cx.entity().downgrade();
        let choice = Segments::new(id, names, at, move |k, window, cx| {
            _ = screen.update(cx, |this, cx| this.set(|s| change(s, k), window, cx));
        });
        choice.into_any_element()
    }

    /// A line of dialogue on the picture, as the settings of the subtitles make it.
    pub(super) fn sample(&self, window: &mut Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        let opacity = self.motion.sample.alpha();
        if opacity < 0.02 {
            return None;
        }
        let size = use_spring("sample-size", self.settings.subtitle_px(), Tune::PANEL, window, cx);
        let boxed = self.settings.subtitle_box;
        let back = use_spring("sample-back", if boxed { 0.8 } else { 0. }, Tune::FADE, window, cx).clamp(0., 1.);
        let text: SharedString =
            tr("Tu crois qu’ils nous entendent, de là-haut ?", "Do you think they hear us up there?").into();
        let width = text_width(&text, SANS, gpui::FontWeight::MEDIUM, size, window).ceil() + 2.;
        let height = size * 1.4;
        let f = self.motion.frame;
        let color = if self.settings.subtitle_yellow { over::subtitle_yellow() } else { over::text() };
        let line = |color, dx: f32, dy: f32| {
            let text = div().medium(size).whitespace_nowrap().text_color(color).child(text.clone());
            div().absolute().left(px(12. + dx)).top(px(2. + dy)).child(text)
        };
        // Text has no shadow here: its outline is the text itself, in black, all around.
        const AROUND: [(f32, f32); 8] =
            [(-1., -1.), (0., -1.4), (1., -1.), (1.4, 0.), (1., 1.), (0., 1.8), (-1., 1.), (-1.4, 0.)];
        let outline = AROUND.iter().filter(|_| !boxed).map(|(dx, dy)| line(over::outline(), *dx, *dy));
        let sample = div()
            .absolute()
            .left(px((f.w - width) / 2. - 12.))
            .top(px(self.motion.drawer.get() - 52. - height / 2.))
            .w(px(width + 24.))
            .h(px(height + 4.))
            .rounded(px(8.))
            .bg(gpui::black().opacity(back))
            .opacity(opacity)
            .children(outline.collect::<Vec<_>>())
            .child(line(color, 0., 0.));
        Some(sample.into_any_element())
    }
}

/// French, then English.
type Words = (&'static str, &'static str);

const SHORTCUTS: [(Words, &[Words]); 7] = [
    (("Rechercher partout", "Search everywhere"), &[("Ctrl", "Ctrl"), ("K", "K")]),
    (("Lecture, pause", "Play, pause"), &[("Espace", "Space")]),
    (("Reculer, avancer de 10 s", "Back, forward 10 s"), &[("←", "←"), ("→", "→")]),
    (("Scènes ou épisodes pendant le film", "Scenes or episodes during the film"), &[("↓", "↓")]),
    (("Audio et sous-titres", "Audio and subtitles"), &[("C", "C")]),
    (("Couper le son", "Mute"), &[("M", "M")]),
    (("Plein écran", "Full screen"), &[("F", "F")]),
];

fn shortcuts(cx: &Context<Screen>) -> Vec<Line> {
    let t = theme(cx);
    let key = |&(fr, en): &Words| {
        div()
            .font_family(MONO)
            .font_weight(gpui::FontWeight::MEDIUM)
            .text_size(px(12.5))
            .px(px(8.))
            .py(px(4.))
            .rounded(px(7.))
            .bg(t.tile)
            .text_color(t.fg)
            .child(tr(fr, en))
    };
    let line = |((fr, en), keys): &(Words, &'static [Words])| Line {
        name: tr(fr, en).into(),
        note: None,
        control: Some(div().flex().gap(px(6.)).children(keys.iter().map(key)).into_any_element()),
    };
    SHORTCUTS.iter().map(line).collect()
}

/// The outputs of the sound server in use: mpv lists the same ones again for each way to reach them.
fn usable(outputs: Vec<AudioDevice>) -> Vec<AudioDevice> {
    let family = ["pipewire/", "pulse/", "alsa/"].into_iter().find(|f| outputs.iter().any(|o| o.name.starts_with(f)));
    let Some(family) = family else { return Vec::new() };
    outputs.into_iter().filter(|o| o.name.starts_with(family)).take(8).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_original_language_is_no_language() {
        let mut settings = Settings { audio: Some("fr".into()), ..Settings::default() };
        apply_habit(&mut settings, AUDIO_LANGUAGE, &"x-silo-original".into());
        assert_eq!(settings.audio, None);
        apply_habit(&mut settings, AUDIO_LANGUAGE, &"ja".into());
        assert_eq!(habit(&settings, AUDIO_LANGUAGE), Value::from("ja"));
        let shown = settings.subtitles;
        apply_habit(&mut settings, SUBTITLE_MODE, &"unheard of".into());
        assert!(settings.subtitles == shown);
    }

    #[test]
    fn each_output_is_offered_once() {
        let device = |name: &str| AudioDevice { name: name.into(), description: name.into() };
        let all = ["auto", "pipewire", "pipewire/hdmi", "pipewire/jack", "pulse/hdmi", "alsa/hw:0"].map(device);
        let names: Vec<_> = usable(all.to_vec()).into_iter().map(|o| o.name).collect();
        assert_eq!(names, ["pipewire/hdmi", "pipewire/jack"]);
        assert!(usable(vec![device("auto")]).is_empty());
    }
}
