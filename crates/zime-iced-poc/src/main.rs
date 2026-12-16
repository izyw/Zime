//! Zime 设置界面 · iced 外观页 POC
//!
//! 目的：验证 iced 0.14 能撑起「侧栏六页 + 外观页三主题卡 + 候选窗预览」这套观感。
//! 只有「外观」页有真实内容，其余页为占位；所有样式为 POC 级，正式版套设计系统。

#![allow(clippy::type_complexity)]

use iced::widget::{button, column, container, row, text};
use iced::{Background, Border, Color, Element, Length, Task, Theme};

fn main() -> iced::Result {
    iced::application(App::default, App::update, App::view)
        .title("Zime 设置 · iced POC")
        .window_size((880.0, 580.0))
        .theme(App::theme)
        .run()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
enum Page {
    #[default]
    General,
    Scheme,
    Appearance,
    Voice,
    Keys,
    Advanced,
}

impl Page {
    const ALL: [Page; 6] = [
        Page::General,
        Page::Scheme,
        Page::Appearance,
        Page::Voice,
        Page::Keys,
        Page::Advanced,
    ];

    fn label(self) -> &'static str {
        match self {
            Page::General => "常规",
            Page::Scheme => "输入方案",
            Page::Appearance => "外观",
            Page::Voice => "语音",
            Page::Keys => "按键与热键",
            Page::Advanced => "高级",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
enum ThemeChoice {
    #[default]
    Light,
    Dark,
    System,
}

impl ThemeChoice {
    fn label(self) -> &'static str {
        match self {
            Self::Light => "浅色",
            Self::Dark => "深色",
            Self::System => "跟随系统",
        }
    }
}

#[derive(Default)]
struct App {
    page: Page,
    theme_choice: ThemeChoice,
}

#[derive(Debug, Clone)]
enum Message {
    SelectPage(Page),
    SelectTheme(ThemeChoice),
}

impl App {
    fn update(&mut self, msg: Message) -> Task<Message> {
        match msg {
            Message::SelectPage(p) => self.page = p,
            Message::SelectTheme(t) => self.theme_choice = t,
        }
        Task::none()
    }

    fn theme(&self) -> Theme {
        match self.theme_choice {
            ThemeChoice::Dark => Theme::Dark,
            // POC：跟随系统暂以浅色占位，正式版读系统深浅色。
            ThemeChoice::System | ThemeChoice::Light => Theme::Light,
        }
    }

    fn view(&self) -> Element<'_, Message> {
        let mut nav = column![text("Zime").size(24)].spacing(6).padding(16);
        nav = nav.push(text("设置").size(12));
        for p in Page::ALL {
            let label = text(p.label()).size(14);
            let b = button(label).width(Length::Fill).padding(10);
            let b = if p == self.page {
                b.style(button::primary)
            } else {
                b.style(button::secondary)
            };
            nav = nav.push(b.on_press(Message::SelectPage(p)));
        }

        let sidebar = container(nav)
            .width(Length::Fixed(200.0))
            .height(Length::Fill)
            .style(|theme: &Theme| container::Style {
                background: Some(Background::Color(
                    theme.extended_palette().background.weak.color,
                )),
                ..Default::default()
            });

        let content: Element<'_, Message> = match self.page {
            Page::Appearance => self.view_appearance(),
            _ => self.view_placeholder(),
        };
        let main = container(content)
            .padding(28)
            .width(Length::Fill)
            .height(Length::Fill);

        row![sidebar, main].height(Length::Fill).into()
    }

    fn view_placeholder(&self) -> Element<'_, Message> {
        column![
            text(self.page.label()).size(24),
            text("这一页在 POC 里是占位：POC 只验证「外观」页的控件与观感。").size(13),
        ]
        .spacing(10)
        .into()
    }

    fn view_appearance(&self) -> Element<'_, Message> {
        let cards = row![
            theme_card(ThemeChoice::Light, self.theme_choice),
            theme_card(ThemeChoice::Dark, self.theme_choice),
            theme_card(ThemeChoice::System, self.theme_choice),
        ]
        .spacing(12);

        column![
            text("外观").size(24),
            text("选一套就行，细节由统一设计系统处理。").size(13),
            cards,
            text("候选窗预览").size(14),
            preview_bar(),
        ]
        .spacing(14)
        .into()
    }
}

fn theme_card(choice: ThemeChoice, current: ThemeChoice) -> Element<'static, Message> {
    let (bg, line, fg) = match choice {
        ThemeChoice::Light => (
            Color::from_rgb8(0xF6, 0xF7, 0xF9),
            Color::from_rgb8(0x1F, 0x24, 0x2B),
            Color::from_rgb8(0xD5, 0xDA, 0xE1),
        ),
        ThemeChoice::Dark => (
            Color::from_rgb8(0x1E, 0x21, 0x26),
            Color::from_rgb8(0xE9, 0xEC, 0xF0),
            Color::from_rgb8(0x3A, 0x40, 0x48),
        ),
        ThemeChoice::System => (
            Color::from_rgb8(0x0F, 0x4C, 0x81),
            Color::from_rgb8(0xFF, 0xFF, 0xFF),
            Color::from_rgb8(0x9D, 0xBF, 0xE0),
        ),
    };

    let bar_a = container(text("").size(6))
        .width(Length::Fixed(64.0))
        .height(Length::Fixed(6.0))
        .style(move |_: &Theme| container::Style {
            background: Some(Background::Color(line)),
            ..Default::default()
        });
    let bar_b = container(text("").size(6))
        .width(Length::Fixed(46.0))
        .height(Length::Fixed(6.0))
        .style(move |_: &Theme| container::Style {
            background: Some(Background::Color(fg)),
            ..Default::default()
        });
    let mini = container(column![bar_a, bar_b].spacing(6))
        .width(Length::Fill)
        .height(Length::Fixed(72.0))
        .padding(12)
        .style(move |_: &Theme| container::Style {
            background: Some(Background::Color(bg)),
            border: Border {
                color: line,
                width: 1.0,
                radius: 6.0.into(),
            },
            ..Default::default()
        });

    let title = if choice == current {
        format!("{}（当前）", choice.label())
    } else {
        choice.label().to_string()
    };
    let body = column![mini, text(title).size(13)].spacing(8);
    let b = button(body).width(Length::Fill).padding(8);
    if choice == current {
        b.style(button::primary).on_press(Message::SelectTheme(choice)).into()
    } else {
        b.style(button::secondary).on_press(Message::SelectTheme(choice)).into()
    }
}

fn preview_bar() -> Element<'static, Message> {
    let bar = container(
        row![
            text("1 子墨").size(13),
            text("2 字么").size(13),
            text("3 姊妹").size(13),
        ]
        .spacing(14),
    )
    .padding(8)
    .style(|theme: &Theme| container::Style {
        background: Some(Background::Color(theme.palette().background)),
        border: Border {
            color: theme.palette().text.scale_alpha(0.2),
            width: 1.0,
            radius: 8.0.into(),
        },
        ..Default::default()
    });

    container(bar)
        .padding(14)
        .style(|theme: &Theme| container::Style {
            background: Some(Background::Color(
                theme.extended_palette().background.weak.color,
            )),
            border: Border {
                color: theme.palette().text.scale_alpha(0.15),
                width: 1.0,
                radius: 8.0.into(),
            },
            ..Default::default()
        })
        .into()
}
