//! The huddle on screen: the call bar above the messages, the incoming-call
//! ring bar, the huddle window (tiles, people strip, shared screen) and the
//! screen-share picker. Split out of `gui/mod.rs` (#27): the methods are the
//! same `impl Gui`, reached from `mod.rs` through `pub(super)`.

use super::*;

impl Gui {
    /// Opens the picker, enumerating the monitors and starting their previews.
    #[cfg(feature = "vp8")]
    pub(super) fn open_share_picker(&mut self) {
        let screens = match crate::calls::screen::monitors::Monitor::all() {
            Ok(s) => s,
            Err(e) => {
                tracing::warn!("monitors could not be enumerated: {e}");
                return;
            }
        };
        if screens.is_empty() {
            tracing::warn!("no monitor to share");
            return;
        }
        let infos: Vec<MonitorInfo> = screens
            .iter()
            .map(|s| MonitorInfo {
                id: s.display_info.id,
                width: s.display_info.width,
                height: s.display_info.height,
                is_primary: s.display_info.is_primary,
            })
            .collect();
        let ids: Vec<u32> = infos.iter().map(|m| m.id).collect();
        let (tx, rx) = std::sync::mpsc::channel();
        // Capturing is blocking: it stays off the graphics thread, and the
        // downscaled previews arrive while the window is already drawn.
        std::thread::spawn(move || {
            let Ok(screens) = crate::calls::screen::monitors::Monitor::all() else {
                return;
            };
            for screen in screens {
                if !ids.contains(&screen.display_info.id) {
                    continue;
                }
                let Ok(img) = screen.capture() else {
                    continue;
                };
                let (w, h) = (img.width(), img.height());
                let Some(thumb) = downscale_thumbnail(img.rgba(), w, h) else {
                    continue;
                };
                if tx
                    .send(ShareThumb {
                        id: screen.display_info.id,
                        width: thumb.0,
                        height: thumb.1,
                        rgba: thumb.2,
                    })
                    .is_err()
                {
                    break;
                }
            }
        });
        self.share_picker = Some(SharePicker {
            screens: infos,
            thumbs: HashMap::new(),
            rx,
        });
    }

    /// The monitor picker shown before a screen share starts.
    pub(super) fn share_picker_dialog(&mut self, ctx: &egui::Context) {
        let mut got_new = false;
        let mut pending = false;
        if let Some(p) = &mut self.share_picker {
            loop {
                match p.rx.try_recv() {
                    Ok(t) => {
                        let image = egui::ColorImage::from_rgba_unmultiplied(
                            [t.width as usize, t.height as usize],
                            &t.rgba,
                        );
                        let tex = ctx.load_texture(
                            format!("share_thumb_{}", t.id),
                            image,
                            egui::TextureOptions::LINEAR,
                        );
                        p.thumbs.insert(t.id, tex);
                        got_new = true;
                    }
                    Err(std::sync::mpsc::TryRecvError::Empty) => {
                        pending = true;
                        break;
                    }
                    Err(std::sync::mpsc::TryRecvError::Disconnected) => break,
                }
            }
        }
        if got_new {
            ctx.request_repaint();
        } else if pending {
            // The previews are still being captured on their own thread. Without
            // a frame request the poll would only run again on the next input,
            // and the thumbnails would appear late or not at all.
            ctx.request_repaint_after(std::time::Duration::from_millis(100));
        }

        let mut chosen: Option<u32> = None;
        let mut cancel = false;
        let modal_resp = modal(ctx, "share_picker").show(ctx, |ui| {
            let Some(p) = &self.share_picker else { return };
            ui.set_min_width(440.0);
            ui.heading(t!("gui.share_screen_title").to_string());
            egui::Grid::new("share_grid")
                .num_columns(2)
                .spacing([12.0, 12.0])
                .show(ui, |ui| {
                    for (i, m) in p.screens.iter().enumerate() {
                        let card = ui.group(|ui| {
                            ui.set_width(200.0);
                            ui.vertical(|ui| {
                                match p.thumbs.get(&m.id) {
                                    Some(tex) => {
                                        ui.add(
                                            egui::Image::new(tex)
                                                .max_size(egui::vec2(190.0, 110.0)),
                                        );
                                    }
                                    None => {
                                        ui.add_space(30.0);
                                        ui.label(
                                            egui::RichText::new(
                                                t!("gui.preview_loading").to_string(),
                                            )
                                            .weak(),
                                        );
                                        ui.add_space(30.0);
                                    }
                                }
                                let primary = if m.is_primary {
                                    t!("gui.screen_primary").to_string()
                                } else {
                                    String::new()
                                };
                                ui.label(
                                    t!(
                                        "gui.screen_label",
                                        n = i + 1,
                                        w = m.width,
                                        h = m.height,
                                        primary = primary
                                    )
                                    .to_string(),
                                );
                            });
                        });
                        if card
                            .response
                            .interact(egui::Sense::click())
                            .on_hover_cursor(egui::CursorIcon::PointingHand)
                            .clicked()
                        {
                            chosen = Some(m.id);
                        }
                        if i % 2 == 1 {
                            ui.end_row();
                        }
                    }
                });
            ui.add_space(8.0);
            if ui.button(t!("gui.cancel").to_string()).clicked() {
                cancel = true;
            }
        });

        if modal_resp.should_close() || cancel {
            self.share_picker = None;
        }
        if let Some(id) = chosen {
            self.app.toggle_call_screen_share(Some(id));
            self.share_picker = None;
        }
    }

    /// The incoming call bar.
    ///
    /// It sits above everything because it is the only thing with a deadline: the
    /// caller hangs up, and a system notification that goes by while you are
    /// looking elsewhere is not enough to avoid missing the call.
    pub(super) fn ring_bar(&mut self, ui: &mut egui::Ui) {
        let Some((channel, caller)) = self
            .snap
            .huddles
            .iter()
            .find(|(_, h)| h.ringing)
            .map(|(id, h)| (id.clone(), h.caller.clone()))
        else {
            self.rejoin_bar(ui);
            return;
        };
        let chi = caller
            .and_then(|u| self.snap.user_names.get(&u).cloned())
            .unwrap_or_else(|| t!("gui.someone").to_string());

        egui::Panel::top("ring").show(ui, |ui| {
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                draw_huddle(ui, true);
                ui.label(egui::RichText::new(t!("gui.is_calling", who = chi).to_string()).strong());
                if ui.button(t!("gui.answer").to_string()).clicked() {
                    self.app.start_call_in(Some(channel.clone()));
                }
                if ui.button(t!("gui.ignore").to_string()).clicked() {
                    self.app.dismiss_ring(channel.clone());
                }
            });
            ui.add_space(4.0);
        });
    }

    /// The way back into a huddle we were invited to as a guest (#61).
    ///
    /// Its conversation is not ours (a DM between two other people), so no
    /// sidebar row leads to it: once the ring was answered, a dropped call
    /// left no way back and the others had to call again. The bar stays
    /// while the huddle runs and we are not in it, until we dismiss it.
    fn rejoin_bar(&mut self, ui: &mut egui::Ui) {
        if self.snap.call.is_some() {
            return;
        }
        let Some((channel, caller)) = self
            .snap
            .huddles
            .iter()
            .find(|(_, h)| h.guest && !h.ringing)
            .map(|(id, h)| (id.clone(), h.caller.clone()))
        else {
            return;
        };
        let who = caller
            .and_then(|u| self.snap.user_names.get(&u).cloned())
            .unwrap_or_else(|| t!("gui.someone").to_string());
        egui::Panel::top("rejoin").show(ui, |ui| {
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                draw_huddle(ui, false);
                ui.label(t!("gui.guest_huddle", who = who).to_string());
                if ui.button(t!("gui.rejoin").to_string()).clicked() {
                    self.app.start_call_in(Some(channel.clone()));
                }
                if close_button(ui)
                    .on_hover_text(t!("gui.rejoin_dismiss_hover").to_string())
                    .clicked()
                {
                    self.app.dismiss_ring(channel.clone());
                }
            });
            ui.add_space(4.0);
        });
    }

    /// The bar for the call in progress, above the messages.
    pub(super) fn call_bar(&mut self, ui: &mut egui::Ui) {
        let Some(c) = self.snap.call.clone() else {
            return;
        };
        ui.horizontal(|ui| {
            let (col, testo) = if let Some(e) = &c.error {
                (pal().danger, t!("gui.call_error", err = e).to_string())
            } else if c.connected {
                (
                    pal().success,
                    t!(
                        "gui.call_active",
                        min = c.seconds / 60,
                        sec = format!("{:02}", c.seconds % 60)
                    )
                    .to_string(),
                )
            } else {
                (pal().text_muted, t!("gui.connecting").to_string())
            };
            ui.label(egui::RichText::new("\u{25cf}").color(col));
            ui.label(testo);
            ui.separator();
            if ui
                .button(if c.muted {
                    t!("gui.unmute").to_string()
                } else {
                    t!("gui.mute").to_string()
                })
                .clicked()
            {
                self.app.toggle_call_mute();
            }
            if ui.button(t!("gui.hang_up").to_string()).clicked() {
                self.app.hang_up("call bar button");
            }
        });
        ui.separator();
    }

    /// The huddle window: who is in the call, and the controls.
    ///
    /// A window of its own, like the official client: a call is not part of
    /// the conversation you are reading, and while it is going you want to be
    /// able to look at something else without losing the controls.
    ///
    /// It is an immediate viewport rather than a deferred one because it
    /// draws from `self`: a deferred one runs on its own and would need a
    /// copy of the state.
    pub(super) fn huddle_window(&mut self, ctx: &egui::Context) {
        let Some(call) = self.snap.call.clone() else {
            return;
        };
        let people = self
            .snap
            .huddles
            .get(&call.channel)
            .map(|h| h.participants.clone())
            .unwrap_or_default();

        let id = egui::ViewportId::from_hash_of("huddle");
        let builder = egui::ViewportBuilder::default()
            .with_app_id("slaq")
            .with_title(t!("gui.huddle_title").to_string())
            .with_inner_size([640.0, 420.0]);

        ctx.show_viewport_immediate(id, builder, |vui, _class| {
            let ctx = &vui.ctx().clone();
            egui::Panel::bottom("huddle_controls").show(vui, |ui| {
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    ui.add_space(8.0);
                    if ui
                        .button(if call.muted {
                            t!("gui.unmute").to_string()
                        } else {
                            t!("gui.mute").to_string()
                        })
                        .clicked()
                    {
                        self.app.toggle_call_mute();
                    }
                    ui.separator();
                    // Reactions and the raised hand, as in the official
                    // client: they travel on the call, everyone sees them.
                    let hand_up = call.raised_hands.contains(&self.snap.me);
                    let hand =
                        self.emoji_icon_button(ui, "raised_hand")
                            .on_hover_text(if hand_up {
                                t!("gui.lower_hand").to_string()
                            } else {
                                t!("gui.raise_hand").to_string()
                            });
                    if hand_up {
                        ui.painter().rect_stroke(
                            hand.rect.expand(1.0),
                            4.0,
                            egui::Stroke::new(2.0_f32, pal().success),
                            egui::StrokeKind::Middle,
                        );
                    }
                    if hand.clicked() {
                        self.app.toggle_call_hand();
                    }
                    if ui
                        .button(t!("gui.invite").to_string())
                        .on_hover_text(t!("gui.invite_to_huddle").to_string())
                        .clicked()
                    {
                        self.people_pick = Some(PeoplePick {
                            ring_into: Some(call.channel.clone()),
                            ..Default::default()
                        });
                    }
                    for emoji in HUDDLE_REACTIONS {
                        if self.emoji_button(ui, emoji) {
                            self.app.call_react(emoji);
                        }
                    }
                    ui.separator();
                    // Sharing needs the VP8 encoder, which is behind the `vp8`
                    // feature because libvpx costs a long first build. Without
                    // it the button stays disabled and says why, rather than
                    // vanishing.
                    #[cfg(feature = "vp8")]
                    if ui
                        .button(if call.sharing_own {
                            t!("gui.stop_sharing").to_string()
                        } else {
                            t!("gui.share_screen").to_string()
                        })
                        .clicked()
                    {
                        if call.sharing_own {
                            self.app.toggle_call_screen_share(None);
                        } else {
                            self.open_share_picker();
                        }
                    }
                    #[cfg(not(feature = "vp8"))]
                    ui.add_enabled(false, egui::Button::new(t!("gui.share_screen").to_string()))
                        .on_disabled_hover_text(t!("gui.vp8_hint").to_string());
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.add_space(8.0);
                        if ui.button(t!("gui.log_out").to_string()).clicked() {
                            self.app.hang_up("huddle window leave button");
                        }
                    });
                });
                ui.add_space(6.0);
            });

            // The huddle invite picker belongs to this window: drawn on the
            // main one it would open behind the call.
            if self
                .people_pick
                .as_ref()
                .is_some_and(|p| p.ring_into.is_some())
            {
                self.people_pick_dialog(ctx);
            }

            // The shared screen is what you are there for, so it takes the room
            // and the faces move to a strip along the bottom. That strip is a
            // panel of its own, declared **before** the central one, so it is given
            // its space first: drawn last, inside the central panel, it was clipped
            // the moment the shared image filled the height (a single tile row is
            // taller than the old fixed reserve).
            let sharing = self.screen_texture(ctx);
            if sharing.is_some() {
                self.huddle_people_strip(vui, &people);
            }

            egui::CentralPanel::default().show(vui, |ui| {
                let state = if let Some(e) = &call.error {
                    t!("gui.call_error", err = e).to_string()
                } else if call.connected {
                    t!(
                        "gui.call_active",
                        min = call.seconds / 60,
                        sec = format!("{:02}", call.seconds % 60)
                    )
                    .to_string()
                } else {
                    t!("gui.connecting").to_string()
                };
                ui.horizontal(|ui| {
                    ui.add_space(8.0);
                    ui.label(state);
                });
                ui.separator();
                match &sharing {
                    Some(tex) => {
                        // The strip above already reserved its space, so the screen
                        // takes whatever is left.
                        ui.vertical_centered(|ui| {
                            ui.add(
                                egui::Image::new(tex)
                                    .max_size(ui.available_size())
                                    .maintain_aspect_ratio(true),
                            );
                        });
                    }
                    None => {
                        if call.screen_on {
                            // The name only when it is readable: an unresolved
                            // id is a number on screen, which says less than
                            // saying nothing.
                            let who = call
                                .sharing
                                .as_ref()
                                .and_then(|u| self.snap.user_names.get(u).cloned())
                                .map(|n| t!("gui.who_is", who = n).to_string())
                                .unwrap_or_else(|| t!("gui.someone_is").to_string());
                            ui.add_space(6.0);
                            ui.vertical_centered(|ui| {
                                ui.label(
                                    egui::RichText::new(
                                        t!("gui.sharing_screen", who = who).to_string(),
                                    )
                                    .weak(),
                                );
                            });
                        }
                        self.huddle_tiles(ui, &people);
                    }
                }
            });

            // The picker belongs to the huddle's viewport, not the main one:
            // drawn from the main window it would appear behind the huddle.
            if self.share_picker.is_some() {
                self.share_picker_dialog(ctx);
            }

            // The window's close button leaves the call: a huddle window with
            // nobody in it would be a lie, and a call still running with no
            // window would be worse.
            if ctx.input(|i| i.viewport().close_requested()) {
                self.app.hang_up("huddle window closed");
            }
        });
    }

    /// The shared screen as a texture, uploaded only when the frame changes.
    ///
    /// The picture arrives as RGBA from the decoder; turning it into a
    /// texture can only happen on the graphics thread, which is here.
    pub(super) fn screen_texture(&mut self, ctx: &egui::Context) -> Option<egui::TextureHandle> {
        let pic = self.snap.screen.clone()?;
        if let Some((have, tex)) = &self.screen_tex {
            if Arc::ptr_eq(have, &pic) {
                return Some(tex.clone());
            }
        }
        let image = egui::ColorImage::from_rgba_unmultiplied(
            [pic.width as usize, pic.height as usize],
            &pic.rgba,
        );
        let tex = ctx.load_texture("huddle_screen", image, egui::TextureOptions::LINEAR);
        self.screen_tex = Some((pic, tex.clone()));
        Some(tex)
    }

    /// The participants strip shown while a screen is shared.
    ///
    /// A panel of its own, declared **before** the central one, so it is given
    /// its space first: drawn last, inside the central panel, it was clipped the
    /// moment the shared image filled the height. It must always show one full
    /// row of tiles — with no minimum the panel settled shorter than a tile and
    /// cut it (worse the more of the window the shared screen took).
    ///
    /// Returns `(needed, shown)`: the height the tiles asked for and the height
    /// the strip actually shows. Equal (or `needed` smaller) means nothing is
    /// cut; a test asserts that.
    pub(super) fn huddle_people_strip(
        &mut self,
        ui: &mut egui::Ui,
        people: &[String],
    ) -> (f32, f32) {
        // The minimum is the height the tiles needed **last frame** (egui panels
        // settle in one frame), so a row is never cut — a guessed constant could
        // be too small for a longer name or a larger type scale. The cap stops a
        // long list from eating the screen; past it the strip scrolls.
        let cap = (ui.ctx().content_rect().height() * 0.4).max(self.huddle_row_min);
        let mut needed = 0.0;
        let mut shown = 0.0;
        let mut row_h = 0.0;
        let out = egui::Panel::bottom("huddle_people")
            .min_size(self.huddle_row_min)
            .max_size(cap)
            .show(ui, |ui| {
                let sc = egui::ScrollArea::vertical()
                    .id_salt("huddle_people_scroll")
                    .max_height(cap)
                    .show(ui, |ui| {
                        row_h = self.huddle_tiles(ui, people);
                    });
                needed = sc.content_size.y;
                shown = sc.inner_rect.height();
            });
        // `min_height` sizes the *panel*; the `ScrollArea` viewport is that minus
        // the panel frame. Reserve exactly one tile row — the leading gap plus the
        // measured tile plus the frame — so a row is never cut. It is measured,
        // not a guessed constant, so a longer name or a larger type scale still
        // fits.
        let frame = (out.response.rect.height() - shown).max(0.0);
        self.huddle_row_min = HUDDLE_LEADING + row_h + frame;
        (needed, shown)
    }

    /// The participants, as tiles with their avatar.
    pub(super) fn huddle_tiles(&mut self, ui: &mut egui::Ui, people: &[String]) -> f32 {
        if people.is_empty() {
            ui.add_space(20.0);
            ui.vertical_centered(|ui| {
                ui.label(egui::RichText::new(t!("gui.nobody_else").to_string()).weak());
            });
            return 0.0;
        }
        ui.add_space(HUDDLE_LEADING);
        let speaker = self.snap.call.as_ref().and_then(|c| c.speaker.clone());
        let self_level = self.snap.call.as_ref().map(|c| c.self_level).unwrap_or(0);
        let me = self.snap.me.clone();
        // Who is muted: the others as the room reports them, ourselves from
        // our own switch (the room does not echo our state back to us).
        let muted: std::collections::BTreeSet<String> = self
            .snap
            .call
            .as_ref()
            .map(|c| {
                let mut m = c.muted_users.clone();
                if c.muted {
                    m.insert(me.clone());
                }
                m
            })
            .unwrap_or_default();
        let hands = self
            .snap
            .call
            .as_ref()
            .map(|c| c.raised_hands.clone())
            .unwrap_or_default();
        let reactions = self
            .snap
            .call
            .as_ref()
            .map(|c| c.reactions.clone())
            .unwrap_or_default();
        if !reactions.is_empty() {
            // They rise and fade: keep drawing until they are gone.
            ui.ctx()
                .request_repaint_after(std::time::Duration::from_millis(33));
        }
        let mut row_h = 0.0;
        ui.horizontal_wrapped(|ui| {
            for u in people {
                let name = self
                    .snap
                    .user_names
                    .get(u)
                    .cloned()
                    .unwrap_or_else(|| u.clone());
                let avatar = self.snap.avatars.get(u).cloned().unwrap_or_default();
                let tex = self.texture(ui.ctx(), &avatar);
                let speaking =
                    speaker.as_deref() == Some(u.as_str()) || (u == &me && self_level >= 8);
                let tile = egui::Frame::NONE
                    .fill(ui.visuals().faint_bg_color)
                    .corner_radius(8.0)
                    .inner_margin(HUDDLE_MARGIN)
                    .show(ui, |ui| {
                        ui.set_width(HUDDLE_TILE_W);
                        ui.vertical_centered(|ui| {
                            let avatar = egui::vec2(HUDDLE_AVATAR, HUDDLE_AVATAR);
                            let avatar_resp = match tex {
                                Some(t) => ui.add(
                                    egui::Image::new(&t)
                                        .fit_to_exact_size(avatar)
                                        .corner_radius(HUDDLE_AVATAR / 2.0),
                                ),
                                None => {
                                    let (rect, resp) =
                                        ui.allocate_exact_size(avatar, egui::Sense::hover());
                                    paint_initials(
                                        ui.painter(),
                                        rect,
                                        u,
                                        &name,
                                        HUDDLE_AVATAR / 2.0,
                                    );
                                    resp
                                }
                            };
                            if speaking {
                                ui.painter().circle_stroke(
                                    avatar_resp.rect.center(),
                                    HUDDLE_AVATAR / 2.0,
                                    egui::Stroke::new(3.0_f32, pal().success),
                                );
                            }
                            if muted.contains(u) {
                                paint_muted_badge(ui.painter(), avatar_resp.rect);
                            }
                            if hands.contains(u) {
                                self.paint_tile_emoji(
                                    ui,
                                    "raised_hand",
                                    avatar_resp.rect,
                                    0.0,
                                    1.0,
                                    false,
                                );
                            }
                            // The latest reaction of theirs, rising and fading
                            // over its few seconds.
                            if let Some(r) = reactions.iter().rev().find(|r| &r.user == u) {
                                let t = (r.at.elapsed().as_secs_f32()
                                    / crate::calls::live::REACTION_TTL.as_secs_f32())
                                .clamp(0.0, 1.0);
                                let emoji = r.emoji.clone();
                                self.paint_tile_emoji(
                                    ui,
                                    &emoji,
                                    avatar_resp.rect,
                                    t,
                                    1.0 - t * t,
                                    true,
                                );
                            }
                            ui.add_space(HUDDLE_GAP);
                            // One line, ellipsized: it bounds the row's height,
                            // so the strip below the screen can reserve exactly
                            // one row (`huddle_people_strip`).
                            ui.add(egui::Label::new(name).truncate());
                        });
                    });
                if row_h == 0.0 {
                    row_h = tile.response.rect.height();
                }
            }
        });
        row_h
    }
}
