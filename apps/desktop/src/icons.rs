//! Prebuilt UI icon set: Lucide 1.91.0 SVG bodies embedded as `rune::Icon`
//! statics. Rune renders them as tinted vectors, so they stay crisp at any
//! size and share no textures.

use rune::{Color, El};

/// Lucide glyphs used by the app. `StarFilled`, `CircleFilled`,
/// `DiamondFilled` and `SquareFilled` are the same geometry drawn as a fill.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Icon {
    Archive,
    ArrowUp,
    BookOpen,
    Bot,
    Brain,
    Check,
    ChevronDown,
    ChevronLeft,
    ChevronRight,
    Circle,
    CircleFilled,
    Clock,
    CloudDownload,
    Code,
    Copy,
    Diff,
    DiamondFilled,
    Ellipsis,
    FilePlus,
    FileText,
    Folder,
    GitBranch,
    Globe,
    Grid2x2,
    Image,
    KeyRound,
    Layers,
    ListFilter,
    LoaderCircle,
    Maximize2,
    MessageCircle,
    Mail,
    MailOpen,
    Network,
    Palette,
    PanelLeft,
    PanelRight,
    PanelRightFilled,
    Pencil,
    Pin,
    PinOff,
    Plug,
    Plus,
    QrCode,
    RefreshCw,
    Search,
    Send,
    Settings,
    Shield,
    SlidersHorizontal,
    Smartphone,
    Sparkles,
    SquareFilled,
    Star,
    StarFilled,
    Terminal,
    ThumbsDown,
    ThumbsUp,
    Trash2,
    Undo2,
    UserRound,
    Wrench,
    X,
}

impl Icon {
    fn source(self) -> &'static rune::Icon {
        match self {
            Self::Network => &NETWORK,
            Self::GitBranch => &GIT_BRANCH,
            Self::Folder => &FOLDER,
            Self::Code => &CODE,
            Self::Archive => &ARCHIVE,
            Self::ArrowUp => &ARROW_UP,
            Self::BookOpen => &BOOK_OPEN,
            Self::Bot => &BOT,
            Self::ListFilter => &LIST_FILTER,
            Self::MessageCircle => &MESSAGE_CIRCLE,
            Self::Palette => &PALETTE,
            Self::PanelLeft => &PANEL_LEFT,
            Self::RefreshCw => &REFRESH_CW,
            Self::Brain => &BRAIN,
            Self::Check => &CHECK,
            Self::ChevronDown => &CHEVRON_DOWN,
            Self::ChevronLeft => &CHEVRON_LEFT,
            Self::ChevronRight => &CHEVRON_RIGHT,
            Self::Circle => &CIRCLE,
            Self::CircleFilled => &CIRCLE_FILLED,
            Self::Clock => &CLOCK,
            Self::CloudDownload => &CLOUD_DOWNLOAD,
            Self::Copy => &COPY,
            Self::Diff => &DIFF,
            Self::Image => &IMAGE,
            Self::PanelRight => &PANEL_RIGHT,
            Self::PanelRightFilled => &PANEL_RIGHT_FILLED,
            Self::DiamondFilled => &DIAMOND_FILLED,
            Self::Ellipsis => &ELLIPSIS,
            Self::FilePlus => &FILE_PLUS,
            Self::FileText => &FILE_TEXT,
            Self::Globe => &GLOBE,
            Self::Grid2x2 => &GRID_2X2,
            Self::KeyRound => &KEY_ROUND,
            Self::Layers => &LAYERS,
            Self::LoaderCircle => &LOADER_CIRCLE,
            Self::Maximize2 => &MAXIMIZE_2,
            Self::Mail => &MAIL,
            Self::MailOpen => &MAIL_OPEN,
            Self::Pencil => &PENCIL,
            Self::Pin => &PIN,
            Self::PinOff => &PIN_OFF,
            Self::Plug => &PLUG,
            Self::Plus => &PLUS,
            Self::QrCode => &QR_CODE,
            Self::Search => &SEARCH,
            Self::Send => &SEND,
            Self::Settings => &SETTINGS,
            Self::Shield => &SHIELD,
            Self::SlidersHorizontal => &SLIDERS_HORIZONTAL,
            Self::Smartphone => &SMARTPHONE,
            Self::Sparkles => &SPARKLES,
            Self::SquareFilled => &SQUARE_FILLED,
            Self::Star => &STAR,
            Self::StarFilled => &STAR_FILLED,
            Self::Terminal => &TERMINAL,
            Self::ThumbsDown => &THUMBS_DOWN,
            Self::ThumbsUp => &THUMBS_UP,
            Self::Trash2 => &TRASH_2,
            Self::Undo2 => &UNDO_2,
            Self::UserRound => &USER_ROUND,
            Self::Wrench => &WRENCH,
            Self::X => &X,
        }
    }
}

// Lucide ISC. Bodies are the published 24-unit geometry; the outer `<g>`
// restates the attributes the `<svg>` root normally supplies.

static BOT: rune::Icon = rune::Icon {
    name: "lucide-bot",
    view: 24.0,
    body: r##"<g fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M12 8V4H8" /><rect width="16" height="12" x="4" y="8" rx="2" /><path d="M2 14h2" /><path d="M20 14h2" /><path d="M15 13v2" /><path d="M9 13v2" /></g>"##,
};

static ARCHIVE: rune::Icon = rune::Icon {
    name: "lucide-archive",
    view: 24.0,
    body: r##"<g fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><rect width="20" height="5" x="2" y="3" rx="1" /><path d="M4 8v11a2 2 0 0 0 2 2h12a2 2 0 0 0 2-2V8" /><path d="M10 12h4" /></g>"##,
};

static CODE: rune::Icon = rune::Icon {
    name: "lucide-code",
    view: 24.0,
    body: r##"<g fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="m16 18 6-6-6-6" /><path d="m8 6-6 6 6 6" /></g>"##,
};

static FOLDER: rune::Icon = rune::Icon {
    name: "lucide-folder",
    view: 24.0,
    body: r##"<g fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M20 20a2 2 0 0 0 2-2V8a2 2 0 0 0-2-2h-7.9a2 2 0 0 1-1.69-.9L9.6 3.9A2 2 0 0 0 7.93 3H4a2 2 0 0 0-2 2v13a2 2 0 0 0 2 2Z" /></g>"##,
};

static GIT_BRANCH: rune::Icon = rune::Icon {
    name: "lucide-git-branch",
    view: 24.0,
    body: r##"<g fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><line x1="6" x2="6" y1="3" y2="15" /><circle cx="18" cy="6" r="3" /><circle cx="6" cy="18" r="3" /><path d="M18 9a9 9 0 0 1-9 9" /></g>"##,
};

static NETWORK: rune::Icon = rune::Icon {
    name: "lucide-network",
    view: 24.0,
    body: r##"<g fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><rect x="16" y="16" width="6" height="6" rx="1" /><rect x="2" y="16" width="6" height="6" rx="1" /><rect x="9" y="2" width="6" height="6" rx="1" /><path d="M5 16v-3a1 1 0 0 1 1-1h12a1 1 0 0 1 1 1v3" /><path d="M12 12V8" /></g>"##,
};

static PALETTE: rune::Icon = rune::Icon {
    name: "lucide-palette",
    view: 24.0,
    body: r##"<g fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M12 22a1 1 0 0 1 0-20 10 9 0 0 1 10 9 5 5 0 0 1-5 5h-2.25a1.75 1.75 0 0 0-1.4 2.8l.3.4a1.75 1.75 0 0 1-1.4 2.8z" /><circle cx="13.5" cy="6.5" r=".5" fill="currentColor" /><circle cx="17.5" cy="10.5" r=".5" fill="currentColor" /><circle cx="6.5" cy="12.5" r=".5" fill="currentColor" /><circle cx="8.5" cy="7.5" r=".5" fill="currentColor" /></g>"##,
};

static LIST_FILTER: rune::Icon = rune::Icon {
    name: "lucide-list-filter",
    view: 24.0,
    body: r##"<g fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M2 5h20" /><path d="M6 12h12" /><path d="M9 19h6" /></g>"##,
};

static MESSAGE_CIRCLE: rune::Icon = rune::Icon {
    name: "lucide-message-circle",
    view: 24.0,
    body: r##"<g fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M2.992 16.342a2 2 0 0 1 .094 1.167l-1.065 3.29a1 1 0 0 0 1.236 1.168l3.413-.998a2 2 0 0 1 1.099.092 10 10 0 1 0-4.777-4.719" /></g>"##,
};

static PANEL_LEFT: rune::Icon = rune::Icon {
    name: "lucide-panel-left",
    view: 24.0,
    body: r##"<g fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><rect width="18" height="18" x="3" y="3" rx="2" /><path d="M9 3v18" /></g>"##,
};

static REFRESH_CW: rune::Icon = rune::Icon {
    name: "lucide-refresh-cw",
    view: 24.0,
    body: r##"<g fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M3 12a9 9 0 0 1 9-9 9.75 9.75 0 0 1 6.74 2.74L21 8" /><path d="M21 3v5h-5" /><path d="M21 12a9 9 0 0 1-9 9 9.75 9.75 0 0 1-6.74-2.74L3 16" /><path d="M8 16H3v5" /></g>"##,
};

static QR_CODE: rune::Icon = rune::Icon {
    name: "lucide-qr-code",
    view: 24.0,
    body: r##"<g fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><rect width="5" height="5" x="3" y="3" rx="1" /><rect width="5" height="5" x="16" y="3" rx="1" /><rect width="5" height="5" x="3" y="16" rx="1" /><path d="M21 16h-3a2 2 0 0 0-2 2v3" /><path d="M21 21v.01" /><path d="M12 7v3a2 2 0 0 1-2 2H7" /><path d="M3 12h.01" /><path d="M12 3h.01" /><path d="M12 16v.01" /><path d="M16 12h1" /><path d="M21 12v.01" /><path d="M12 21v-1" /></g>"##,
};

static SMARTPHONE: rune::Icon = rune::Icon {
    name: "lucide-smartphone",
    view: 24.0,
    body: r##"<g fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><rect width="14" height="20" x="5" y="2" rx="2" ry="2" /><path d="M12 18h.01" /></g>"##,
};

static ARROW_UP: rune::Icon = rune::Icon {
    name: "lucide-arrow-up",
    view: 24.0,
    body: r##"<path fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" d="m5 12 7-7 7 7" />
  <path fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" d="M12 19V5" />"##,
};

static BOOK_OPEN: rune::Icon = rune::Icon {
    name: "lucide-book-open",
    view: 24.0,
    body: r##"<path fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" d="M12 5v16" />
  <path fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" d="M20.001 19A2 2 0 0 0 22 17V5a2 2 0 0 0-1.999-2L16 3.002A5 5 0 0 0 12 5a5 5 0 0 0-4-2H4a2 2 0 0 0-2 2v12a2 2 0 0 0 1.999 2H8a5 5 0 0 1 4 2 5 5 0 0 1 4-2z" />"##,
};

static BRAIN: rune::Icon = rune::Icon {
    name: "lucide-brain",
    view: 24.0,
    body: r##"<path fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" d="M12 18V5" />
  <path fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" d="M15 13a4.17 4.17 0 0 1-3-4 4.17 4.17 0 0 1-3 4" />
  <path fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" d="M17.707 6.294A3 3 0 1 0 12 5a3 3 0 1 0-5.707 1.294" />
  <path fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" d="M17.996 5.125a4 4 0 0 1 2.526 5.77" />
  <path fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" d="M18 18a4 4 0 0 0 2-7.465" />
  <path fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" d="M19.967 17.482a4 4 0 1 1-7.967.517 4 4 0 1 1-7.967-.517" />
  <path fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" d="M6 18a4 4 0 0 1-2-7.465" />
  <path fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" d="M6.004 5.125a4 4 0 0 0-2.526 5.77" />"##,
};

static CHECK: rune::Icon = rune::Icon {
    name: "lucide-check",
    view: 24.0,
    body: r##"<path fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" d="M20 6 9 17l-5-5" />"##,
};

static CHEVRON_DOWN: rune::Icon = rune::Icon {
    name: "lucide-chevron-down",
    view: 24.0,
    body: r##"<path fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" d="m6 9 6 6 6-6" />"##,
};

static CHEVRON_LEFT: rune::Icon = rune::Icon {
    name: "lucide-chevron-left",
    view: 24.0,
    body: r##"<path fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" d="m15 18-6-6 6-6" />"##,
};

static CHEVRON_RIGHT: rune::Icon = rune::Icon {
    name: "lucide-chevron-right",
    view: 24.0,
    body: r##"<path fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" d="m9 18 6-6-6-6" />"##,
};

static CIRCLE: rune::Icon = rune::Icon {
    name: "lucide-circle-outline",
    view: 24.0,
    body: r##"<circle fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" cx="12" cy="12" r="10" />"##,
};

static LOADER_CIRCLE: rune::Icon = rune::Icon {
    name: "lucide-loader-circle",
    view: 24.0,
    body: r##"<path fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" d="M21 12a9 9 0 1 1-6.219-8.56" />"##,
};

static MAXIMIZE_2: rune::Icon = rune::Icon {
    name: "lucide-maximize-2",
    view: 24.0,
    body: r##"<path fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" d="M15 3h6v6" />
  <path fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" d="m21 3-7 7" />
  <path fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" d="m3 21 7-7" />
  <path fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" d="M9 21H3v-6" />"##,
};

static CIRCLE_FILLED: rune::Icon = rune::Icon {
    name: "lucide-circle",
    view: 24.0,
    body: r##"<circle fill="currentColor" stroke="currentColor" stroke-width="1" stroke-linejoin="round" cx="12" cy="12" r="10" />"##,
};

static CLOCK: rune::Icon = rune::Icon {
    name: "lucide-clock",
    view: 24.0,
    body: r##"<circle fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" cx="12" cy="12" r="10" />
  <path fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" d="M12 6v6l4 2" />"##,
};

static CLOUD_DOWNLOAD: rune::Icon = rune::Icon {
    name: "lucide-cloud-download",
    view: 24.0,
    body: r##"<path fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" d="M12 13v8l-4-4" />
  <path fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" d="m12 21 4-4" />
  <path fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" d="M4.393 15.269A7 7 0 1 1 15.71 8h1.79a4.5 4.5 0 0 1 2.436 8.284" />"##,
};

static FILE_PLUS: rune::Icon = rune::Icon {
    name: "lucide-file-plus",
    view: 24.0,
    body: r##"<path fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" d="M15 2H6a2 2 0 0 0-2 2v16a2 2 0 0 0 2 2h12a2 2 0 0 0 2-2V7Z" />
  <path fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" d="M14 2v4a2 2 0 0 0 2 2h4" />
  <path fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" d="M9 15h6" />
  <path fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" d="M12 18v-6" />"##,
};

static FILE_TEXT: rune::Icon = rune::Icon {
    name: "lucide-file-text",
    view: 24.0,
    body: r##"<path fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" d="M15 2H6a2 2 0 0 0-2 2v16a2 2 0 0 0 2 2h12a2 2 0 0 0 2-2V7Z" />
  <path fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" d="M14 2v4a2 2 0 0 0 2 2h4" />
  <path fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" d="M10 9H8" />
  <path fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" d="M16 13H8" />
  <path fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" d="M16 17H8" />"##,
};

static GLOBE: rune::Icon = rune::Icon {
    name: "lucide-globe",
    view: 24.0,
    body: r##"<circle fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" cx="12" cy="12" r="10" />
  <path fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" d="M12 2a14.5 14.5 0 0 0 0 20 14.5 14.5 0 0 0 0-20" />
  <path fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" d="M2 12h20" />"##,
};

static TERMINAL: rune::Icon = rune::Icon {
    name: "lucide-terminal",
    view: 24.0,
    body: r##"<path fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" d="m4 17 6-6-6-6" />
  <path fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" d="M12 19h8" />"##,
};

static WRENCH: rune::Icon = rune::Icon {
    name: "lucide-wrench",
    view: 24.0,
    body: r##"<path fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" d="M14.7 6.3a1 1 0 0 0 0 1.4l1.6 1.6a1 1 0 0 0 1.4 0l3.77-3.77a6 6 0 0 1-7.94 7.94l-6.91 6.91a2.12 2.12 0 0 1-3-3l6.91-6.91a6 6 0 0 1 7.94-7.94l-3.76 3.76z" />"##,
};

static COPY: rune::Icon = rune::Icon {
    name: "lucide-copy",
    view: 24.0,
    body: r##"<rect fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" width="14" height="14" x="8" y="8" rx="2" ry="2" />
  <path fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" d="M4 16c-1.1 0-2-.9-2-2V4c0-1.1.9-2 2-2h10c1.1 0 2 .9 2 2" />"##,
};

static DIAMOND_FILLED: rune::Icon = rune::Icon {
    name: "lucide-diamond",
    view: 24.0,
    body: r##"<path fill="currentColor" stroke="currentColor" stroke-width="1" stroke-linejoin="round" d="M2.7 10.3a2.41 2.41 0 0 0 0 3.41l7.59 7.59a2.41 2.41 0 0 0 3.41 0l7.59-7.59a2.41 2.41 0 0 0 0-3.41L13.7 2.71a2.41 2.41 0 0 0-3.41 0Z" />"##,
};

static ELLIPSIS: rune::Icon = rune::Icon {
    name: "lucide-ellipsis",
    view: 24.0,
    body: r##"<circle fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" cx="12" cy="12" r="1" />
  <circle fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" cx="19" cy="12" r="1" />
  <circle fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" cx="5" cy="12" r="1" />"##,
};

static GRID_2X2: rune::Icon = rune::Icon {
    name: "lucide-grid-2x2",
    view: 24.0,
    body: r##"<path fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" d="M12 3v18" />
  <path fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" d="M3 12h18" />
  <rect fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" x="3" y="3" width="18" height="18" rx="2" />"##,
};

static KEY_ROUND: rune::Icon = rune::Icon {
    name: "lucide-key-round",
    view: 24.0,
    body: r##"<path fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" d="M2.586 17.414A2 2 0 0 0 2 18.828V21a1 1 0 0 0 1 1h3a1 1 0 0 0 1-1v-1a1 1 0 0 1 1-1h1a1 1 0 0 0 1-1v-1a1 1 0 0 1 1-1h.172a2 2 0 0 0 1.414-.586l.814-.814a6.5 6.5 0 1 0-4-4z" />
  <circle fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" cx="16.5" cy="7.5" r=".5" fill="currentColor" />"##,
};

static LAYERS: rune::Icon = rune::Icon {
    name: "lucide-layers",
    view: 24.0,
    body: r##"<path fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" d="M12.83 2.18a2 2 0 0 0-1.66 0L2.6 6.08a1 1 0 0 0 0 1.83l8.58 3.91a2 2 0 0 0 1.66 0l8.58-3.9a1 1 0 0 0 0-1.83z" />
  <path fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" d="M2 12a1 1 0 0 0 .58.91l8.6 3.91a2 2 0 0 0 1.65 0l8.58-3.9A1 1 0 0 0 22 12" />
  <path fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" d="M2 17a1 1 0 0 0 .58.91l8.6 3.91a2 2 0 0 0 1.65 0l8.58-3.9A1 1 0 0 0 22 17" />"##,
};

static PLUG: rune::Icon = rune::Icon {
    name: "lucide-plug",
    view: 24.0,
    body: r##"<path fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" d="M12 22v-5" />
  <path fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" d="M15 8V2" />
  <path fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" d="M17 8a1 1 0 0 1 1 1v4a4 4 0 0 1-4 4h-4a4 4 0 0 1-4-4V9a1 1 0 0 1 1-1z" />
  <path fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" d="M9 8V2" />"##,
};

static PLUS: rune::Icon = rune::Icon {
    name: "lucide-plus",
    view: 24.0,
    body: r##"<path fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" d="M5 12h14" />
  <path fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" d="M12 5v14" />"##,
};

static SEARCH: rune::Icon = rune::Icon {
    name: "lucide-search",
    view: 24.0,
    body: r##"<path fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" d="m21 21-4.34-4.34" />
  <circle fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" cx="11" cy="11" r="8" />"##,
};

static SEND: rune::Icon = rune::Icon {
    name: "lucide-send",
    view: 24.0,
    body: r##"<path fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" d="M10.03 15.76a3 3 0 0 0-1.8-1.8l-5.71-2.08a1 1 0 0 1 .1-1.8l17-7a1 1 0 0 1 1.3 1.3l-7 17a1 1 0 0 1-1.86-.04z" />
  <path fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" d="M20.7 3.3 9.34 14.66" />"##,
};

static SETTINGS: rune::Icon = rune::Icon {
    name: "lucide-settings",
    view: 24.0,
    body: r##"<path fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" d="M9.671 4.136a2.34 2.34 0 0 1 4.659 0 2.34 2.34 0 0 0 3.319 1.915 2.34 2.34 0 0 1 2.33 4.033 2.34 2.34 0 0 0 0 3.831 2.34 2.34 0 0 1-2.33 4.033 2.34 2.34 0 0 0-3.319 1.915 2.34 2.34 0 0 1-4.659 0 2.34 2.34 0 0 0-3.32-1.915 2.34 2.34 0 0 1-2.33-4.033 2.34 2.34 0 0 0 0-3.831A2.34 2.34 0 0 1 6.35 6.051a2.34 2.34 0 0 0 3.319-1.915" />
  <circle fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" cx="12" cy="12" r="3" />"##,
};

static SHIELD: rune::Icon = rune::Icon {
    name: "lucide-shield",
    view: 24.0,
    body: r##"<path fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" d="M20 13c0 5-3.5 7.5-7.66 8.95a1 1 0 0 1-.67-.01C7.5 20.5 4 18 4 13V6a1 1 0 0 1 1-1c2 0 4.5-1.2 6.24-2.72a1.17 1.17 0 0 1 1.52 0C14.51 3.81 17 5 19 5a1 1 0 0 1 1 1z" />"##,
};

static SLIDERS_HORIZONTAL: rune::Icon = rune::Icon {
    name: "lucide-sliders-horizontal",
    view: 24.0,
    body: r##"<path fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" d="M10 5H3" />
  <path fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" d="M12 19H3" />
  <path fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" d="M14 3v4" />
  <path fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" d="M16 17v4" />
  <path fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" d="M21 12h-9" />
  <path fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" d="M21 19h-5" />
  <path fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" d="M21 5h-7" />
  <path fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" d="M8 10v4" />
  <path fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" d="M8 12H3" />"##,
};

static SPARKLES: rune::Icon = rune::Icon {
    name: "lucide-sparkles",
    view: 24.0,
    body: r##"<path fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" d="M11.017 2.814a1 1 0 0 1 1.966 0l1.051 5.558a2 2 0 0 0 1.594 1.594l5.558 1.051a1 1 0 0 1 0 1.966l-5.558 1.051a2 2 0 0 0-1.594 1.594l-1.051 5.558a1 1 0 0 1-1.966 0l-1.051-5.558a2 2 0 0 0-1.594-1.594l-5.558-1.051a1 1 0 0 1 0-1.966l5.558-1.051a2 2 0 0 0 1.594-1.594z" />
  <path fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" d="M20 2v4" />
  <path fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" d="M22 4h-4" />
  <circle fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" cx="4" cy="20" r="2" />"##,
};

static SQUARE_FILLED: rune::Icon = rune::Icon {
    name: "lucide-square",
    view: 24.0,
    body: r##"<rect fill="currentColor" stroke="currentColor" stroke-width="1" stroke-linejoin="round" width="18" height="18" x="3" y="3" rx="2" />"##,
};

static STAR: rune::Icon = rune::Icon {
    name: "lucide-star",
    view: 24.0,
    body: r##"<path fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" d="M11.525 2.295a.53.53 0 0 1 .95 0l2.31 4.679a2.12 2.12 0 0 0 1.595 1.16l5.166.756a.53.53 0 0 1 .294.904l-3.736 3.638a2.12 2.12 0 0 0-.611 1.878l.882 5.14a.53.53 0 0 1-.771.56l-4.618-2.428a2.12 2.12 0 0 0-1.973 0L6.396 21.01a.53.53 0 0 1-.77-.56l.881-5.139a2.12 2.12 0 0 0-.611-1.879L2.16 9.795a.53.53 0 0 1 .294-.906l5.165-.755a2.12 2.12 0 0 0 1.597-1.16z" />"##,
};

static STAR_FILLED: rune::Icon = rune::Icon {
    name: "lucide-star",
    view: 24.0,
    body: r##"<path fill="currentColor" stroke="currentColor" stroke-width="1" stroke-linejoin="round" d="M11.525 2.295a.53.53 0 0 1 .95 0l2.31 4.679a2.12 2.12 0 0 0 1.595 1.16l5.166.756a.53.53 0 0 1 .294.904l-3.736 3.638a2.12 2.12 0 0 0-.611 1.878l.882 5.14a.53.53 0 0 1-.771.56l-4.618-2.428a2.12 2.12 0 0 0-1.973 0L6.396 21.01a.53.53 0 0 1-.77-.56l.881-5.139a2.12 2.12 0 0 0-.611-1.879L2.16 9.795a.53.53 0 0 1 .294-.906l5.165-.755a2.12 2.12 0 0 0 1.597-1.16z" />"##,
};

static THUMBS_DOWN: rune::Icon = rune::Icon {
    name: "lucide-thumbs-down",
    view: 24.0,
    body: r##"<path fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" d="M9 18.12 10 14H4.17a2 2 0 0 1-1.92-2.56l2.33-8A2 2 0 0 1 6.5 2H20a2 2 0 0 1 2 2v8a2 2 0 0 1-2 2h-2.76a2 2 0 0 0-1.79 1.11L12 22a3.13 3.13 0 0 1-3-3.88" />
  <path fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" d="M17 14V2" />"##,
};

static THUMBS_UP: rune::Icon = rune::Icon {
    name: "lucide-thumbs-up",
    view: 24.0,
    body: r##"<path fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" d="M15 5.88 14 10h5.83a2 2 0 0 1 1.92 2.56l-2.33 8A2 2 0 0 1 17.5 22H4a2 2 0 0 1-2-2v-8a2 2 0 0 1 2-2h2.76a2 2 0 0 0 1.79-1.11L12 2a3.13 3.13 0 0 1 3 3.88" />
  <path fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" d="M7 10v12" />"##,
};

static UNDO_2: rune::Icon = rune::Icon {
    name: "lucide-undo-2",
    view: 24.0,
    body: r##"<path fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" d="M9 14 4 9l5-5" />
  <path fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" d="M4 9h10.5a5.5 5.5 0 0 1 5.5 5.5 5.5 5.5 0 0 1-5.5 5.5H11" />"##,
};

static PENCIL: rune::Icon = rune::Icon {
    name: "lucide-pencil",
    view: 24.0,
    body: r##"<path fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" d="M21.174 6.812a1 1 0 0 0-3.986-3.987L3.842 16.174a2 2 0 0 0-.5.83l-1.321 4.352a.5.5 0 0 0 .623.622l4.353-1.32a2 2 0 0 0 .83-.497z" />
  <path fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" d="m15 5 4 4" />"##,
};

static USER_ROUND: rune::Icon = rune::Icon {
    name: "lucide-user-round",
    view: 24.0,
    body: r##"<circle fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" cx="12" cy="8" r="5" />
  <path fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" d="M20 21a8 8 0 0 0-16 0" />"##,
};

static MAIL: rune::Icon = rune::Icon {
    name: "lucide-mail",
    view: 24.0,
    body: r##"<g fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><rect width="20" height="16" x="2" y="4" rx="2" /><path d="m22 7-8.97 5.7a1.94 1.94 0 0 1-2.06 0L2 7" /></g>"##,
};

static MAIL_OPEN: rune::Icon = rune::Icon {
    name: "lucide-mail-open",
    view: 24.0,
    body: r##"<g fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M21.2 8.4c.5.38.8.97.8 1.6v10a2 2 0 0 1-2 2H4a2 2 0 0 1-2-2V10a2 2 0 0 1 .8-1.6l8-6a2 2 0 0 1 2.4 0l8 6Z" /><path d="m22 10-8.97 5.7a1.94 1.94 0 0 1-2.06 0L2 10" /></g>"##,
};

static PIN: rune::Icon = rune::Icon {
    name: "lucide-pin",
    view: 24.0,
    body: r##"<g fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M12 17v5" /><path d="M9 10.76a2 2 0 0 1-1.11 1.79l-1.78.9A2 2 0 0 0 5 15.24V16a1 1 0 0 0 1 1h12a1 1 0 0 0 1-1v-.76a2 2 0 0 0-1.11-1.79l-1.78-.9A2 2 0 0 1 15 10.76V7a1 1 0 0 1 1-1 2 2 0 0 0 0-4H8a2 2 0 0 0 0 4 1 1 0 0 1 1 1z" /></g>"##,
};

static PIN_OFF: rune::Icon = rune::Icon {
    name: "lucide-pin-off",
    view: 24.0,
    body: r##"<g fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M12 17v5" /><path d="M15 9.34V7a1 1 0 0 1 1-1 2 2 0 0 0 0-4H7.89" /><path d="m2 2 20 20" /><path d="M9 9v1.76a2 2 0 0 1-1.11 1.79l-1.78.9A2 2 0 0 0 5 15.24V16a1 1 0 0 0 1 1h11" /></g>"##,
};

static TRASH_2: rune::Icon = rune::Icon {
    name: "lucide-trash-2",
    view: 24.0,
    body: r##"<g fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M3 6h18" /><path d="M19 6v14c0 1-1 2-2 2H7c-1 0-2-1-2-2V6" /><path d="M8 6V4c0-1 1-2 2-2h4c1 0 2 1 2 2v2" /><line x1="10" x2="10" y1="11" y2="17" /><line x1="14" x2="14" y1="11" y2="17" /></g>"##,
};

static X: rune::Icon = rune::Icon {
    name: "lucide-x",
    view: 24.0,
    body: r##"<path fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" d="M18 6 6 18" />
  <path fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" d="m6 6 12 12" />"##,
};

static DIFF: rune::Icon = rune::Icon {
    name: "lucide-diff",
    view: 24.0,
    body: r##"<g fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M12 3v14" /><path d="M5 10h14" /><path d="M5 21h14" /></g>"##,
};

static IMAGE: rune::Icon = rune::Icon {
    name: "lucide-image",
    view: 24.0,
    body: r##"<g fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><rect width="18" height="18" x="3" y="3" rx="2" ry="2" /><circle cx="9" cy="9" r="2" /><path d="m21 15-3.086-3.086a2 2 0 0 0-2.828 0L6 21" /></g>"##,
};

static PANEL_RIGHT: rune::Icon = rune::Icon {
    name: "lucide-panel-right",
    view: 24.0,
    body: r##"<g fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><rect width="18" height="18" x="3" y="3" rx="2" /><path d="M15 3v18" /></g>"##,
};

// The same panel with its side filled: shown while it is open.
static PANEL_RIGHT_FILLED: rune::Icon = rune::Icon {
    name: "wot-panel-right-filled",
    view: 24.0,
    body: r##"<g fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><rect width="18" height="18" x="3" y="3" rx="2" /><path d="M15 3h4a2 2 0 0 1 2 2v14a2 2 0 0 1-2 2h-4z" fill="currentColor" /></g>"##,
};

/// One tinted icon in a square slot. The element keeps `key`, so callers can
/// address the icon exactly where their old drawn-shape icon was.
pub(crate) fn icon(key: &str, kind: Icon, size: f32, tint: Color) -> El {
    rune::icon(kind.source(), size)
        .key(key.to_string())
        .shrink()
        .color(tint)
        .a11y_hidden()
}
