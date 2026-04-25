use eframe::egui;
use egui::{pos2, Align2, Color32, FontId, Painter, Rect, Stroke, Vec2};
use rand::seq::SliceRandom;
use std::collections::HashMap;
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::runtime::Runtime;
use tokio::sync::mpsc::{self, UnboundedSender, UnboundedReceiver};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum Language {
    English,
    Russian,
}

struct MorseTrainer {
    language: Language,
    current_morse: String,
    decoded_text: String,
    target_text: String,
    space_down: bool,
    press_start: Option<Instant>,
    session_start: Instant,
    dot_threshold: Duration,
    pause_threshold: Duration,
    morse_maps: HashMap<Language, HashMap<String, char>>,
    char_sets: HashMap<Language, Vec<char>>,
    feedback: Option<(String, bool)>,
    feedback_time: Option<Instant>,

    // Async state
    rt: Runtime,
    decode_tx: Arc<UnboundedSender<u64>>,
    decode_rx: UnboundedReceiver<u64>,
    decode_id: u64,
    is_waiting_for_pause: bool,
}

impl MorseTrainer {
    fn new() -> Self {
        let rt = Runtime::new().expect("Failed to create tokio runtime");
        let (tx, rx) = mpsc::unbounded_channel();

        let mut trainer = Self {
            language: Language::English,
            current_morse: String::new(),
            decoded_text: String::new(),
            target_text: String::new(),
            space_down: false,
            press_start: None,
            session_start: Instant::now(),
            dot_threshold: Duration::from_millis(250),
            pause_threshold: Duration::from_millis(800),
            morse_maps: HashMap::new(),
            char_sets: HashMap::new(),
            feedback: None,
            feedback_time: None,
            rt,
            decode_tx: Arc::new(tx),
            decode_rx: rx,
            decode_id: 0,
            is_waiting_for_pause: false,
        };

        trainer.build_morse_tables();
        trainer.generate_target();
        trainer
    }

    fn build_morse_tables(&mut self) {
        let en_map: HashMap<String, char> = [
            (".-", 'A'), ("-...", 'B'), ("-.-.", 'C'), ("-..", 'D'), (".", 'E'),
            ("..-.", 'F'), ("--.", 'G'), ("....", 'H'), ("..", 'I'), (".---", 'J'),
            ("-.-", 'K'), (".-..", 'L'), ("--", 'M'), ("-.", 'N'), ("---", 'O'),
            (".--.", 'P'), ("--.-", 'Q'), (".-.", 'R'), ("...", 'S'), ("-", 'T'),
            ("..-", 'U'), ("...-", 'V'), (".--", 'W'), ("-..-", 'X'), ("-.--", 'Y'),
            ("--..", 'Z'),
        ].into_iter().map(|(k, v)| (k.to_string(), v)).collect();

        let ru_map: HashMap<String, char> = [
            (".-", 'А'), ("-...", 'Б'), (".--", 'В'), ("--.", 'Г'), ("-..", 'Д'),
            (".", 'Е'), ("...-", 'Ж'), ("--..", 'З'), ("..", 'И'), (".---", 'Й'),
            ("-.-", 'К'), (".-..", 'Л'), ("--", 'М'), ("-.", 'Н'), ("---", 'О'),
            (".--.", 'П'), (".-.", 'Р'), ("...", 'С'), ("-", 'Т'), ("..-", 'У'),
            ("..-.", 'Ф'), ("....", 'Х'), ("-.-.", 'Ц'), ("---.", 'Ч'), ("----", 'Ш'),
            ("--.-.", 'Щ'), ("--.--", 'Ъ'), ("-.--", 'Ы'), ("-..-", 'Ь'), ("..-..", 'Э'),
            ("..--", 'Ю'), (".-.-", 'Я'),
        ].into_iter().map(|(k, v)| (k.to_string(), v)).collect();

        self.morse_maps.insert(Language::English, en_map.clone());
        self.char_sets.insert(Language::English, en_map.values().cloned().collect());
        self.morse_maps.insert(Language::Russian, ru_map.clone());
        self.char_sets.insert(Language::Russian, ru_map.values().cloned().collect());
    }

    fn generate_target(&mut self) {
        let chars = self.char_sets.get(&self.language).unwrap();
        let len = rand::random::<usize>() % 3 + 3;
        let mut rng = rand::thread_rng();
        self.target_text = (0..len)
            .map(|_| chars.choose(&mut rng).unwrap())
            .collect();
    }

    fn decode_current_morse(&mut self) {
        if self.current_morse.is_empty() {
            return;
        }
        let map = self.morse_maps.get(&self.language).unwrap();
        let ch = map.get(&self.current_morse).copied().unwrap_or('?');
        self.decoded_text.push(ch);
        self.current_morse.clear();
        self.is_waiting_for_pause = false;
    }

    fn schedule_async_decode(&mut self) {
        if self.current_morse.is_empty() {
            return;
        }
        self.decode_id += 1;
        let current_id = self.decode_id;
        let tx = Arc::clone(&self.decode_tx);
        let pause = self.pause_threshold;

        // Запускаем асинхронную задачу в фоне
        self.rt.spawn(async move {
            tokio::time::sleep(pause).await;
            let _ = tx.send(current_id);
        });
        self.is_waiting_for_pause = true;
    }

    fn check_input(&mut self) {
        if self.decoded_text == self.target_text {
            self.feedback = Some(("✅ Совпадение! Новый раунд.".to_string(), true));
            self.decoded_text.clear();
            self.current_morse.clear();
            self.generate_target();
        } else {
            self.feedback = Some(("❌ Не совпадает. Попробуйте снова.".to_string(), false));
        }
        self.feedback_time = Some(Instant::now());
    }

    fn format_duration(d: Duration) -> String {
        let secs = d.as_secs();
        format!("{:02}:{:02}", secs / 60, secs % 60)
    }

    fn draw_morse_tree(&self, painter: &mut egui::Painter, rect: egui::Rect) {
        // Ограничиваем область отрисовки и центрируем
        let tree_rect = rect.intersect(egui::Rect::from_min_size(
            rect.min,
            egui::Vec2::new(rect.width(), rect.height().min(280.0)),
        ));

        let cx = tree_rect.center().x;
        let cy = tree_rect.top() + tree_rect.height() * 0.08;
        let dx = tree_rect.width() / 18.0;  // Горизонтальный шаг
        let dy = tree_rect.height() / 6.0;  // Вертикальный шаг (глубина)

        // Структура узла: (символ, морзе-код, глубина, сеточный_x)
        let nodes = match self.language {
            Language::English => vec![
                ("", "", 0, 0.0),
                ("E", ".", 1, -2.0), ("T", "-", 1, 2.0),
                ("I", "..", 2, -3.0), ("A", ".-", 2, -1.0), ("N", "-.", 2, 1.0), ("M", "--", 2, 3.0),
                ("S", "...", 3, -4.0), ("U", "..-", 3, -2.0), ("R", ".-.", 3, 0.0), ("W", ".--", 3, 2.0),
                ("D", "-..", 3, -1.0), ("K", "-.-", 3, 1.0), ("G", "--.", 3, 3.0), ("O", "---", 3, 4.0),
                // Уровень 4 (завершает алфавит)
                ("H", "....", 4, -4.5), ("V", "...-", 4, -3.5), ("F", "..-.", 4, -2.5), ("L", ".-..", 4, -1.5),
                ("P", ".--.", 4, -0.5), ("J", ".---", 4, 0.5), ("B", "-...", 4, 1.5), ("X", "-..-", 4, 2.5),
                ("C", "-.-.", 4, 4.5), ("Y", "-.--", 4, 4.5), ("Z", "--..", 4, 5.5), ("Q", "--.-", 4, 6.5),
            ],
            Language::Russian => vec![
                ("", "", 0, 0.0),
                ("Е", ".", 1, -4.0), ("Т", "-", 1, 4.0),
                ("И", "..", 2, -6.0), ("А", ".-", 2, -2.0), ("Н", "-.", 2, 2.0), ("М", "--", 2, 6.0),
                ("С", "...", 3, -8.0), ("У", "..-", 3, -4.0), ("Р", ".-.", 3, 0.0), ("В", ".--", 3, 4.0),
                ("Д", "-..", 3, -2.0), ("К", "-.-", 3, 2.0), ("Г", "--.", 3, 6.0), ("О", "---", 3, 8.0),
                ("Х", "....", 4, -9.0), ("Ж", "...-", 4, -7.0), ("Ф", "..-.", 4, -5.0), ("Л", ".-..", 4, -3.0),
                ("П", ".--.", 4, -1.0), ("Й", ".---", 4, 1.0), ("Б", "-...", 4, 3.0), ("Ь", "-..-", 4, 5.0),
                ("Ц", "-.-.", 4, 7.0), ("Ы", "-.--", 4, 9.0), ("З", "--..", 4, 11.0), ("Щ", "--.-", 4, 13.0),
                ("Ч", "---.", 4, 15.0), ("Ш", "----", 4, 17.0), ("Ъ", "--.--", 4, 19.0), ("Э", "..-..", 4, 21.0),
            ],
        };

        // Рёбра: (индекс_родителя, индекс_ребёнка)
        let edges = match self.language {
            Language::English => vec![
                (0, 1), (0, 2), (1, 3), (1, 4), (2, 5), (2, 6), (3, 7), (3, 8), (4, 9), (4, 10), (5, 11), (5, 12), (6, 13), (6, 14),
                (7, 15), (7, 16), (8, 17), (8, 18), (9, 19), (9, 20), (10, 21), (10, 22), (11, 23), (11, 24), (12, 25), (12, 26)
            ],
            Language::Russian => vec![
                (0, 1), (0, 2), (1, 3), (1, 4), (2, 5), (2, 6), (3, 7), (3, 8), (4, 9), (4, 10), (5, 11), (5, 12), (6, 13), (6, 14),
                (7, 15), (7, 16), (8, 17), (8, 18), (9, 19), (9, 20), (10, 21), (10, 22), (11, 23), (11, 24), (12, 25), (12, 26),
                (13, 27), (14, 28)
            ],
        };

        let stroke = egui::Stroke::new(1.5, egui::Color32::from_gray(140));
        let to_pos = |(ch, _, depth, gx): &&(&str, &str, usize, f32)| {
            egui::pos2(cx + gx * dx, cy + *depth as f32 * dy)
        };

        // 1. Рисуем линии
        for &(p, c) in &edges {
            painter.line_segment([to_pos(&&nodes[p]), to_pos(&&nodes[c])], stroke);
        }

        // 2. Рисуем узлы
        let node_r = 10.0;
        let font_size = if tree_rect.height() > 220.0 { 9.0 } else { 8.0 };
        for n in &nodes {
            let center = to_pos(&n);
            painter.circle(center, node_r, egui::Color32::from_gray(35), stroke);

            let label = if n.0.is_empty() { "Старт" } else { &format!("{}\n{}", n.0, n.1) };
            painter.text(
                center,
                egui::Align2::CENTER_CENTER,
                label,
                egui::FontId::proportional(font_size),
                egui::Color32::WHITE,
            );
        }
    }
}

impl eframe::App for MorseTrainer {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        let now = Instant::now();
        let space_held = ctx.input(|i| i.key_down(egui::Key::Space));

        // Обработка пробела
        if space_held && !self.space_down {
            self.space_down = true;
            self.press_start = Some(now);
        } else if !space_held && self.space_down {
            self.space_down = false;
            if let Some(start) = self.press_start {
                let duration = now.duration_since(start);
                let symbol = if duration < self.dot_threshold { "." } else { "-" };
                self.current_morse.push_str(symbol);
                self.schedule_async_decode();
            }
        }

        // Проверка асинхронного результата декодирования
        while let Ok(id) = self.decode_rx.try_recv() {
            if id == self.decode_id {
                self.decode_current_morse();
            }
        }

        // Скрытие фидбека через 2 секунды
        if let Some(time) = self.feedback_time {
            if now.duration_since(time) > Duration::from_secs(2) {
                self.feedback = None;
            }
        }

        egui::CentralPanel::default().show(ctx, |ui| {
            ui.horizontal(|ui| {
                ui.heading("📡 Тренер Азбуки Морзе");
                ui.separator();
                ui.label(format!("⏱ {}", Self::format_duration(now.duration_since(self.session_start))));
                if self.is_waiting_for_pause {
                    ui.spinner();
                    ui.label("⏳ Ожидание паузы...");
                }
            });

            ui.separator();
            ui.horizontal(|ui| {
                egui::ComboBox::from_id_source("lang_combo")
                    .selected_text(match self.language {
                        Language::English => "🇬🇧 English",
                        Language::Russian => "🇷🇺 Русский",
                    })
                    .show_ui(ui, |ui| {
                        ui.selectable_value(&mut self.language, Language::English, "🇬🇧 English");
                        ui.selectable_value(&mut self.language, Language::Russian, "🇷🇺 Русский");
                    });

                if ui.button("🔄 Новая цель").clicked() {
                    self.generate_target();
                    self.decoded_text.clear();
                    self.current_morse.clear();
                }

                ui.separator();
                if ui.button("🗑 Очистить всё").clicked() {
                    self.decoded_text.clear();
                    self.current_morse.clear();
                }
            });

            ui.separator();
            ui.horizontal(|ui| {
                ui.label("🎯 Цель:");
                ui.label(egui::RichText::new(&self.target_text).monospace().size(22.0).strong());
            });

            ui.horizontal(|ui| {
                ui.label("📝 Ввод:");
                let decoded_color = match &self.feedback {
                    Some((_, true)) => Color32::GREEN,
                    Some((_, false)) => Color32::RED,
                    None => Color32::YELLOW,
                };
                ui.label(egui::RichText::new(&self.decoded_text).monospace().size(22.0).color(decoded_color));
                if !self.current_morse.is_empty() {
                    ui.label(egui::RichText::new(&self.current_morse).monospace().size(22.0).color(Color32::LIGHT_BLUE));
                }
            });

            if let Some((msg, _)) = &self.feedback {
                ui.label(msg);
            }

            ui.separator();
            ui.label("🌳 Дерево Морзе (масштабируемое)");

            // Резервируем место под дерево и рисуем
            let tree_area = ui.available_rect_before_wrap();
            let max_tree_h = 250.0;
            let tree_rect = Rect::from_min_size(
                tree_area.min,
                Vec2::new(tree_area.width(), tree_area.height().min(max_tree_h))
            );
            ui.allocate_rect(tree_rect, egui::Sense::hover());
            self.draw_morse_tree(&mut ui.painter_at(tree_rect), tree_rect);
            ui.advance_cursor_after_rect(tree_rect);
        });

        // Обработка Enter
        ctx.input_mut(|i| {
            if i.consume_key(egui::Modifiers::NONE, egui::Key::Enter) {
                self.check_input();
            }
        });
    }
}

fn main() -> eframe::Result {
    let native_options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([550.0, 650.0])
            .with_min_inner_size([400.0, 500.0]),
        ..Default::default()
    };
    eframe::run_native(
        "Morse Trainer Async",
        native_options,
        Box::new(|_cc| Ok(Box::new(MorseTrainer::new()))),
    )
}