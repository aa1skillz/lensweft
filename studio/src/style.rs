use std::borrow::Cow;

use gpui::{AssetSource, SharedString, Styled, Svg, px, rgb, svg};

#[derive(Clone, Copy)]
pub struct Theme {
    pub workspace: u32,
    pub panel: u32,
    pub titlebar: u32,
    pub canvas: u32,
    pub border: u32,
    pub ink: u32,
    pub muted: u32,
    pub accent: u32,
    pub selection: u32,
    pub danger: u32,
    pub node: u32,
    pub edge: u32,
    pub hover: u32,
    pub focus: u32,
}

impl Theme {
    pub const DARK: Self = Self {
        workspace: 0x1b1e23,
        panel: 0x171a1f,
        titlebar: 0x14171b,
        canvas: 0x13161a,
        border: 0x343a43,
        ink: 0xe3e7ee,
        muted: 0xa0a9b6,
        accent: 0x78a4ff,
        selection: 0x253852,
        danger: 0xf08080,
        node: 0x22262c,
        edge: 0x778390,
        hover: 0x272c34,
        focus: 0xb4ceff,
    };

    pub const LIGHT: Self = Self {
        workspace: 0xffffff,
        panel: 0xf5f6f8,
        titlebar: 0xedeff2,
        canvas: 0xf8f9fb,
        border: 0xdce1e7,
        ink: 0x252b34,
        muted: 0x5e6877,
        accent: 0x2563d9,
        selection: 0xe8f0ff,
        danger: 0xb92f37,
        node: 0xffffff,
        edge: 0x8994a4,
        hover: 0xedf0f4,
        focus: 0x1543a3,
    };
}

pub const PRIMARY: u32 = 0x2563d9;
pub const WHITE: u32 = 0xffffff;

#[derive(Clone, Copy)]
pub enum Icon {
    Mark,
    Workflow,
    File,
    Actions,
    Properties,
    Steps,
    Canvas,
    Layout,
    Check,
    Down,
    Right,
    Undo,
    Info,
    Moon,
    Sun,
    Log,
    Branch,
    Start,
    Stop,
    Plus,
    Close,
}

impl Icon {
    fn asset(self) -> &'static str {
        match self {
            Self::Mark => "mark-blue.svg",
            Self::Workflow => "workflow.svg",
            Self::File => "file-text.svg",
            Self::Actions => "panel-left.svg",
            Self::Properties => "panel-right.svg",
            Self::Steps => "checklist.svg",
            Self::Canvas => "canvas.svg",
            Self::Layout => "auto-layout.svg",
            Self::Check => "check.svg",
            Self::Down => "arrow-down.svg",
            Self::Right => "arrow-right.svg",
            Self::Undo => "undo.svg",
            Self::Info => "info.svg",
            Self::Moon => "moon.svg",
            Self::Sun => "sun.svg",
            Self::Log => "terminal.svg",
            Self::Branch => "branch.svg",
            Self::Start => "play.svg",
            Self::Stop => "stop.svg",
            Self::Plus => "plus.svg",
            Self::Close => "close.svg",
        }
    }

    pub fn glyph(self, color: u32) -> Svg {
        svg()
            .path(self.asset())
            .size(px(16.))
            .flex_none()
            .text_color(rgb(color))
    }
}

pub struct Assets;

macro_rules! assets {
    ($($path:literal),+ $(,)?) => {
        impl AssetSource for Assets {
            fn load(&self, path: &str) -> gpui::Result<Option<Cow<'static, [u8]>>> {
                Ok(match path {
                    $($path => Some(Cow::Borrowed(include_bytes!(concat!("../assets/", $path)))),)+
                    _ => None,
                })
            }

            fn list(&self, path: &str) -> gpui::Result<Vec<SharedString>> {
                Ok([$($path),+].into_iter()
                    .filter(|name| name.starts_with(path))
                    .map(SharedString::from)
                    .collect())
            }
        }
    };
}

assets!(
    "mark-blue.svg",
    "workflow.svg",
    "file-text.svg",
    "panel-left.svg",
    "panel-right.svg",
    "checklist.svg",
    "canvas.svg",
    "auto-layout.svg",
    "check.svg",
    "arrow-down.svg",
    "arrow-right.svg",
    "undo.svg",
    "info.svg",
    "moon.svg",
    "sun.svg",
    "terminal.svg",
    "branch.svg",
    "play.svg",
    "stop.svg",
    "plus.svg",
    "close.svg",
);
