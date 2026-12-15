use super::*;
use ab_glyph::{Font, FontRef, ScaleFont, point};
use adovinci::fonts::{Catalog, installed};
use std::sync::Arc;

#[derive(Default)]
pub(super) struct FontPicker {
    catalog: Option<&'static Catalog>,
    scan: Option<mpsc::Receiver<&'static Catalog>>,
    query: String,
    previews: HashMap<(String, bool, bool), Option<TextureHandle>>,
}

impl FontPicker {
    fn catalog(&mut self, ctx: &Context) -> Option<&'static Catalog> {
        if self.catalog.is_none() {
            let scan = self.scan.get_or_insert_with(|| {
                let (tx, rx) = mpsc::channel();
                let ctx = ctx.clone();
                thread::spawn(move || {
                    let _ = tx.send(installed());
                    ctx.request_repaint();
                });
                rx
            });
            self.catalog = scan.try_recv().ok();
        }
        self.catalog
    }

    pub(super) fn show(&mut self, ui: &mut Ui, c: &mut Clip) {
        label(ui, "TITLE TEXT");
        ui.add(
            TextEdit::multiline(&mut c.text)
                .hint_text("Enter title text")
                .desired_rows(3)
                .desired_width(f32::INFINITY),
        );
        ui.add_space(6.);
        label(ui, "FONT FAMILY");
        let catalog = self.catalog(ui.ctx());
        let picker = ComboBox::from_id_salt("font-family")
            .width(ui.available_width())
            .truncate()
            .selected_text(c.font.as_str())
            .close_behavior(PopupCloseBehavior::CloseOnClickOutside);
        let popup = picker.show_ui(ui, |ui| {
            let query = ui.add(
                TextEdit::singleline(&mut self.query)
                    .hint_text("Search installed fonts")
                    .desired_width(ui.available_width()),
            );
            let Some(catalog) = catalog else {
                ui.spinner();
                ui.small("Finding installed fonts…");
                return query;
            };
            let search = self.query.trim().to_lowercase();
            let matches: Vec<_> = catalog
                .families()
                .iter()
                .filter(|(_, key)| key.contains(&search))
                .collect();
            if matches.is_empty() {
                ui.small(if catalog.families().is_empty() {
                    "No installed font families found"
                } else {
                    "No matching fonts"
                });
                return query;
            }
            if query.has_focus()
                && matches.len() == 1
                && ui.input(|i| i.key_pressed(eframe::egui::Key::Enter))
            {
                c.font.clone_from(&matches[0].0);
                ui.memory_mut(|m| m.close_popup());
                return query;
            }
            ScrollArea::vertical()
                .id_salt(("font-results", search))
                .max_height(235.)
                .auto_shrink([false, true])
                .show_rows(ui, 46., matches.len(), |ui, rows| {
                    for row in rows {
                        let (name, _) = matches[row];
                        let (rect, response) =
                            ui.allocate_exact_size(vec2(ui.available_width(), 46.), Sense::click());
                        let selected = name.eq_ignore_ascii_case(&c.font);
                        response.widget_info(|| {
                            WidgetInfo::selected(WidgetType::SelectableLabel, true, selected, name)
                        });
                        if selected || response.hovered() || response.has_focus() {
                            let fill = if selected {
                                ui.visuals().selection.bg_fill
                            } else {
                                ui.visuals().widgets.hovered.weak_bg_fill
                            };
                            ui.painter().rect_filled(rect, 5, fill);
                        }
                        let painter = ui.painter().with_clip_rect(rect.intersect(ui.clip_rect()));
                        painter.text(
                            rect.min + vec2(8., 4.),
                            Align2::LEFT_TOP,
                            name,
                            FontId::proportional(13.),
                            if selected {
                                MINT
                            } else {
                                ui.visuals().text_color()
                            },
                        );
                        if let Some(preview) =
                            self.preview(ui.ctx(), catalog, name, c.bold, c.italic)
                        {
                            painter.image(
                                preview.id(),
                                Rect::from_min_size(
                                    rect.min + vec2(8., 20.),
                                    preview.size_vec2() / 2.,
                                ),
                                Rect::from_min_max(Pos2::ZERO, pos2(1., 1.)),
                                ui.visuals().text_color(),
                            );
                        } else {
                            painter.text(
                                rect.min + vec2(8., 22.),
                                Align2::LEFT_TOP,
                                "Preview unavailable",
                                FontId::proportional(11.),
                                DIM,
                            );
                        }
                        if response.clicked() {
                            c.font.clone_from(name);
                            ui.memory_mut(|m| m.close_popup());
                        }
                    }
                });
            query
        });
        if popup.response.clicked() {
            if let Some(query) = popup.inner {
                self.query.clear();
                query.request_focus();
            }
        }
        if let Some(catalog) = catalog {
            if let Some(preview) = self.preview(ui.ctx(), catalog, &c.font, c.bold, c.italic) {
                ui.add(
                    Image::new((preview.id(), preview.size_vec2() / 2.))
                        .tint(ui.visuals().text_color()),
                );
            } else if catalog.face(&c.font, c.bold, c.italic).is_none() {
                ui.small("Font unavailable on this computer. Rendering uses a fallback.");
            }
        }

        ui.horizontal_wrapped(|ui| {
            ui.toggle_value(&mut c.bold, "Bold");
            ui.toggle_value(&mut c.italic, "Italic");
        });
        ui.horizontal_wrapped(|ui| {
            ui.label("Alignment");
            for (value, caption) in [("left", "Left"), ("center", "Center"), ("right", "Right")] {
                ui.selectable_value(&mut c.align, value.into(), caption);
            }
        });
        ui.horizontal(|ui| {
            ui.label("Text color");
            color(ui, &mut c.color);
        });
        ui.horizontal(|ui| {
            let mut backdrop = !c.background.is_empty();
            if ui.checkbox(&mut backdrop, "Backdrop").changed() {
                c.background = if backdrop {
                    "000000b0".into()
                } else {
                    String::new()
                };
            }
            if backdrop {
                color(ui, &mut c.background);
            }
        });
    }

    fn preview(
        &mut self,
        ctx: &Context,
        catalog: &Catalog,
        name: &str,
        bold: bool,
        italic: bool,
    ) -> Option<&TextureHandle> {
        self.previews
            .entry((name.to_owned(), bold, italic))
            .or_insert_with(|| {
                let face = catalog.face(name, bold, italic)?;
                let image = catalog.with_face_data(face, font_sample)??;
                Some(ctx.load_texture("font sample", Arc::new(image), TextureOptions::LINEAR))
            })
            .as_ref()
    }
}

fn color(ui: &mut Ui, value: &mut String) {
    let (r, g, b, a) = match (value.len(), u32::from_str_radix(value, 16)) {
        (6, Ok(rgb)) => ((rgb >> 16) as u8, (rgb >> 8) as u8, rgb as u8, 255),
        (8, Ok(rgba)) => (
            (rgba >> 24) as u8,
            (rgba >> 16) as u8,
            (rgba >> 8) as u8,
            rgba as u8,
        ),
        _ => (255, 255, 255, 255),
    };
    let mut rgba = [r, g, b, a];
    if ui.color_edit_button_srgba_unmultiplied(&mut rgba).changed() {
        let [r, g, b, a] = rgba;
        *value = if a == 255 {
            format!("{r:02x}{g:02x}{b:02x}")
        } else {
            format!("{r:02x}{g:02x}{b:02x}{a:02x}")
        };
    }
    ui.small(format!("#{}", value.to_uppercase()));
}

fn font_sample(bytes: &[u8], index: u32) -> Option<ColorImage> {
    let font = FontRef::try_from_slice_and_index(bytes, index).ok()?;
    let scaled = font.as_scaled(38.);
    let mut x = 2.;
    let mut previous = None;
    let mut glyphs = Vec::new();
    for ch in "Aa Bb 123".chars() {
        let id = scaled.glyph_id(ch);
        if let Some(previous) = previous {
            x += scaled.kern(previous, id);
        }
        if let Some(glyph) = scaled.outline_glyph(id.with_scale_and_position(38., point(x, 32.))) {
            glyphs.push(glyph);
        }
        x += scaled.h_advance(id);
        previous = Some(id);
    }
    if glyphs.is_empty() {
        return None;
    }
    let width = (x.ceil() as usize + 3).min(400);
    let height = 46;
    let mut coverage = vec![0u8; width * height];
    for glyph in glyphs {
        let bounds = glyph.px_bounds();
        glyph.draw(|x, y, alpha| {
            let x = bounds.min.x as i32 + x as i32;
            let y = bounds.min.y as i32 + y as i32;
            if x >= 0 && y >= 0 && (x as usize) < width && (y as usize) < height {
                let pixel = &mut coverage[y as usize * width + x as usize];
                *pixel = (*pixel).max((alpha * 255.) as u8);
            }
        });
    }
    let mut image = ColorImage::new([width, height], Color32::TRANSPARENT);
    for (pixel, alpha) in image.pixels.iter_mut().zip(coverage) {
        *pixel = Color32::from_white_alpha(alpha);
    }
    Some(image)
}
