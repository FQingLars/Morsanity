mod leaderboard;

use eframe::egui;
use egui::{Color32, Rect, Vec2};
use leaderboard::{Leaderboard, LeaderboardEntry};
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

    // Leaderboard / scoring
    leaderboard: Leaderboard,
    show_leaderboard: bool,
    show_name_dialog: bool,
    player_name_input: String,
    score: u64,
    total_attempts: u64,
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
            dot_threshold: Duration::from_millis(125),
            pause_threshold: Duration::from_millis(600),
            morse_maps: HashMap::new(),
            char_sets: HashMap::new(),
            feedback: None,
            feedback_time: None,
            rt,
            decode_tx: Arc::new(tx),
            decode_rx: rx,
            decode_id: 0,
            is_waiting_for_pause: false,
            leaderboard: Leaderboard::load(),
            show_leaderboard: false,
            show_name_dialog: false,
            player_name_input: String::new(),
            score: 0,
            total_attempts: 0,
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
        let len = rand::random::<usize>() % 3 + 5;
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
        self.total_attempts += 1;
        if self.decoded_text == self.target_text {
            self.score += 100;
            self.feedback = Some((format!("✅ Совпадение! +100 очков (Всего: {})", self.score), true));
            self.decoded_text.clear();
            self.current_morse.clear();
            self.generate_target();
        } else {
            self.feedback = Some(("❌ Не совпадает. Попробуйте снова.".to_string(), false));
        }
        self.feedback_time = Some(Instant::now());
    }

    fn submit_score(&mut self) {
        if self.player_name_input.trim().is_empty() {
            return;
        }
        let lang_str = match self.language {
            Language::English => "English",
            Language::Russian => "Russian",
        };
        let entry = LeaderboardEntry {
            name: self.player_name_input.trim().to_string(),
            language: lang_str.to_string(),
            score: self.score,
            time_seconds: Instant::now().duration_since(self.session_start).as_secs(),
            date: Leaderboard::current_date(),
        };
        self.leaderboard.add(entry);
        self.show_name_dialog = false;
        self.player_name_input.clear();
        self.score = 0;
        self.total_attempts = 0;
        self.session_start = Instant::now();
    }

    fn format_duration(d: Duration) -> String {
        let secs = d.as_secs();
        format!("{:02}:{:02}", secs / 60, secs % 60)
    }

    fn draw_morse_tree(&self, painter: &egui::Painter, rect: Rect) {
        // Ограничиваем область рисования
        let max_h = rect.height().min(320.0);
        let tree_rect = Rect::from_min_size(rect.min, egui::vec2(rect.width(), max_h));

        let cx = tree_rect.center().x;
        let top = tree_rect.top() + 15.0;
        let dy = (tree_rect.height() - 30.0) / 4.0; // 4 уровня
        let dx = tree_rect.width() / 16.0;          // Шаг по горизонтали

        // Узлы: (символ, морзе, глубина, позиция_x_от_центра)
        let nodes = match self.language {
            Language::English => vec![
                // Уровень 0
                ("", "", 0, 0.0),
                // Уровень 1
                ("E", ".", 1, -4.0), ("T", "-", 1, 4.0),
                // Уровень 2
                ("I", "..", 2, -6.0), ("A", ".-", 2, -2.0), ("N", "-.", 2, 2.0), ("M", "--", 2, 6.0),
                // Уровень 3
                ("S", "...", 3, -7.0), ("U", "..-", 3, -5.0), ("R", ".-.", 3, -3.0), ("W", ".--", 3, -1.0),
                ("D", "-..", 3, 1.0), ("K", "-.-", 3, 3.0), ("G", "--.", 3, 5.0), ("O", "---", 3, 7.0),
                // Уровень 4 (здесь появляется C)
                ("H", "....", 4, -7.5), ("V", "...-", 4, -6.5), ("F", "..-.", 4, -5.5), ("L", ".-..", 4, -4.5),
                ("P", ".--.", 4, -3.5), ("J", ".---", 4, -2.5), ("B", "-...", 4, -1.5), ("X", "-..-", 4, -0.5),
                ("C", "-.-.", 4, 0.5), ("Y", "-.--", 4, 1.5), ("Z", "--..", 4, 2.5), ("Q", "--.-", 4, 3.5),
            ],
            Language::Russian => vec![
                // Уровень 0
                ("", "", 0, 0.0),
                // Уровень 1
                ("Е", ".", 1, -4.0), ("Т", "-", 1, 4.0),
                // Уровень 2
                ("И", "..", 2, -6.0), ("А", ".-", 2, -2.0), ("Н", "-.", 2, 2.0), ("М", "--", 2, 6.0),
                // Уровень 3
                ("С", "...", 3, -7.0), ("У", "..-", 3, -5.0), ("Р", ".-.", 3, -3.0), ("В", ".--", 3, -1.0),
                ("Д", "-..", 3, 1.0), ("К", "-.-", 3, 3.0), ("Г", "--.", 3, 5.0), ("О", "---", 3, 7.0),
                // Уровень 4
                ("Х", "....", 4, -7.5), ("Ж", "...-", 4, -6.5), ("Ф", "..-.", 4, -5.5), ("Л", ".-..", 4, -4.5),
                ("П", ".--.", 4, -3.5), ("Й", ".---", 4, -2.5), ("Б", "-...", 4, -1.5), ("Ь", "-..-", 4, -0.5),
                ("Ц", "-.-.", 4, 0.5), ("Ы", "-.--", 4, 1.5), ("З", "--..", 4, 2.5), ("Щ", "--.-", 4, 3.5),
            ],
        };

        // Рёбра дерева: (индекс_родителя, индекс_ребёнка)
        let edges = [
            // Корень -> Уровень 1
            (0, 1), (0, 2),
            // Уровень 1 -> Уровень 2
            (1, 3), (1, 4), (2, 5), (2, 6),
            // Уровень 2 -> Уровень 3
            (3, 7), (3, 8), (4, 9), (4, 10), (5, 11), (5, 12), (6, 13), (6, 14),
            // Уровень 3 -> Уровень 4
            (7, 15), (7, 16), (8, 17), (8, 18), (9, 19), (9, 20), (10, 21), (10, 22),
            (11, 23), (11, 24), (12, 25), (12, 26),
        ];

        let pos = |depth: usize, gx: f32| {
            egui::pos2(cx + gx * dx, top + depth as f32 * dy)
        };

        // Рисуем линии
        for &(p_idx, c_idx) in &edges {
            if c_idx < nodes.len() {
                let p = &nodes[p_idx];
                let c = &nodes[c_idx];
                painter.line_segment(
                    [pos(p.2, p.3 as f32), pos(c.2, c.3 as f32)],
                    egui::Stroke::new(2.0, egui::Color32::from_gray(160)),
                );
            }
        }

        // Рисуем узлы
        let radius = 11.0;
        for (_i, n) in nodes.iter().enumerate() {
            let center = pos(n.2, n.3 as f32);
            let bg = egui::Color32::from_gray(30);
            painter.circle(center, radius, bg, egui::Stroke::new(1.5, egui::Color32::from_gray(160)));

            let text = if n.0.is_empty() { "Старт" } else { &format!("{}\n{}", n.0, n.1) };
            painter.text(
                center,
                egui::Align2::CENTER_CENTER,
                text,
                egui::FontId::proportional(9.0),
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
                ui.separator();
                ui.label(format!("🏅 Очки: {}", self.score));
                if self.is_waiting_for_pause {
                    ui.spinner();
                    ui.label("⏳ Ожидание паузы...");
                }
            });

            ui.separator();
            ui.horizontal(|ui| {
egui::ComboBox::from_id_salt("lang_combo")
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

                ui.separator();
                if ui.button("🏆 Таблица лидеров").clicked() {
                    self.show_leaderboard = !self.show_leaderboard;
                }
                if ui.button("💾 Сохранить счёт").clicked() {
                    if self.score > 0 {
                        self.show_name_dialog = true;
                    } else {
                        self.feedback = Some(("Нет очков для сохранения.".to_string(), false));
                        self.feedback_time = Some(Instant::now());
                    }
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

        // Окно таблицы лидеров
        if self.show_leaderboard {
            egui::Window::new("🏆 Таблица лидеров")
                .collapsible(false)
                .resizable(true)
                .default_size([450.0, 350.0])
                .show(ctx, |ui| {
                    if self.leaderboard.entries.is_empty() {
                        ui.label("Пока нет записей.");
                    } else {
                        egui::Grid::new("leaderboard_grid")
                            .striped(true)
                            .num_columns(5)
                            .show(ui, |ui| {
                                ui.label(egui::RichText::new("#").strong());
                                ui.label(egui::RichText::new("Имя").strong());
                                ui.label(egui::RichText::new("Язык").strong());
                                ui.label(egui::RichText::new("Очки").strong());
                                ui.label(egui::RichText::new("Время").strong());
                                ui.label(egui::RichText::new("Дата").strong());
                                ui.end_row();

                                for (i, entry) in self.leaderboard.entries.iter().enumerate() {
                                    ui.label(format!("{}", i + 1));
                                    ui.label(&entry.name);
                                    ui.label(&entry.language);
                                    ui.label(format!("{}", entry.score));
                                    ui.label(Leaderboard::formatted_time(Duration::from_secs(entry.time_seconds)));
                                    ui.label(&entry.date);
                                    ui.end_row();
                                }
                            });
                    }
                    ui.separator();
                    if ui.button("Закрыть").clicked() {
                        self.show_leaderboard = false;
                    }
                });
        }

        // Диалог ввода имени
        if self.show_name_dialog {
            egui::Window::new("💾 Сохранить счёт")
                .collapsible(false)
                .resizable(false)
                .default_size([300.0, 120.0])
                .show(ctx, |ui| {
                    ui.label("Введите ваше имя:");
                    ui.text_edit_singleline(&mut self.player_name_input);
                    ui.horizontal(|ui| {
                        if ui.button("Сохранить").clicked() {
                            self.submit_score();
                        }
                        if ui.button("Отмена").clicked() {
                            self.show_name_dialog = false;
                            self.player_name_input.clear();
                        }
                    });
                });

            // Enter в диалоге подтверждает сохранение
            ctx.input_mut(|i| {
                if i.consume_key(egui::Modifiers::NONE, egui::Key::Enter) {
                    self.submit_score();
                }
            });
        }

        // Обработка Enter (проверка ввода) только если диалог закрыт
        if !self.show_name_dialog {
            ctx.input_mut(|i| {
                if i.consume_key(egui::Modifiers::NONE, egui::Key::Enter) {
                    self.check_input();
                }
            });
        }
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