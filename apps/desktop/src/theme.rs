//! Appearance palettes, per-device appearance settings, and fixed-colour helpers.
//!
//! The default palette is exactly the app's existing dark tokens, so the default look is
//! pixel-identical. Every other theme maps official palette anchors (sources named next to each
//! entry below) onto our semantic roles: the surface ladder (`window_bg` < `app_bg` <
//! `sidebar_bg` < `shell_bg` < `surface` < ... < `selected` in dark themes, inverted in light
//! themes), text levels, borders, and semantic status colours. Where an official accent failed
//! the 4.5:1 text contrast on our surfaces, its mapped role was lightened (dark themes) or
//! darkened (light themes) — never the threshold. Tinted backgrounds are blends of an official
//! accent over the theme's shell surface.
//!
//! There is no global accent: themes change neutrals and semantic status colours only. Wot faces
//! and avatar accents keep their own fixed colours (see `fixed()`).

use rune::{Color, color};
use serde_json::Value;
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::path::Path;
use std::sync::OnceLock;

/// Every colour role in a [`Palette`]. Roles are resolved from the default palette's hex values
/// inside `c(hex)` so existing call sites keep working unchanged.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[repr(usize)]
pub enum Role {
    WindowBg,
    AppBg,
    SidebarBg,
    ShellBg,
    Surface,
    RaisedSoft,
    Surface2,
    Selected,
    BubbleEdit,
    ModalBg,
    TableHead,
    Border,
    Border2,
    Border3,
    DimBorder,
    Gutter,
    Text,
    TextBright,
    Text2,
    Text3,
    Muted,
    MetaBright,
    MetaBody,
    DateText,
    Amber,
    Red,
    Green,
    Info,
    RailBlue,
    CodeFg,
    AddFg,
    DelFg,
    SwitchOn,
    SwitchOnHover,
    SwitchOffTrack,
    SwitchOffHover,
    SwitchOffBorder,
    SwitchThumbTop,
    SwitchThumbBottom,
    SwitchThumbBorder,
    InverseBg,
    InverseFg,
    OnAccent,
    OnDanger,
    RunningTint,
    SuccessTint,
    DangerTint,
    WarningTint,
    MutedTint,
    WarningSoftBg,
    WarningTagBg,
    DiffAddBg,
    DiffDelBg,
    ShadowSm,
    ShadowMed,
    ShadowCard,
    Scrim,
    DropScrim,
    DropPanel,
}

impl Role {
    pub const COUNT: usize = 59;
    pub const ALL: [Role; Role::COUNT] = [
        Role::WindowBg,
        Role::AppBg,
        Role::SidebarBg,
        Role::ShellBg,
        Role::Surface,
        Role::RaisedSoft,
        Role::Surface2,
        Role::Selected,
        Role::BubbleEdit,
        Role::ModalBg,
        Role::TableHead,
        Role::Border,
        Role::Border2,
        Role::Border3,
        Role::DimBorder,
        Role::Gutter,
        Role::Text,
        Role::TextBright,
        Role::Text2,
        Role::Text3,
        Role::Muted,
        Role::MetaBright,
        Role::MetaBody,
        Role::DateText,
        Role::Amber,
        Role::Red,
        Role::Green,
        Role::Info,
        Role::RailBlue,
        Role::CodeFg,
        Role::AddFg,
        Role::DelFg,
        Role::SwitchOn,
        Role::SwitchOnHover,
        Role::SwitchOffTrack,
        Role::SwitchOffHover,
        Role::SwitchOffBorder,
        Role::SwitchThumbTop,
        Role::SwitchThumbBottom,
        Role::SwitchThumbBorder,
        Role::InverseBg,
        Role::InverseFg,
        Role::OnAccent,
        Role::OnDanger,
        Role::RunningTint,
        Role::SuccessTint,
        Role::DangerTint,
        Role::WarningTint,
        Role::MutedTint,
        Role::WarningSoftBg,
        Role::WarningTagBg,
        Role::DiffAddBg,
        Role::DiffDelBg,
        Role::ShadowSm,
        Role::ShadowMed,
        Role::ShadowCard,
        Role::Scrim,
        Role::DropScrim,
        Role::DropPanel,
    ];

    #[inline]
    pub fn index(self) -> usize {
        self as usize
    }

    /// Match the default token hex values the existing UI passes to `c()`. Roles whose default
    /// value duplicates another role (switch internals, on-accent ink) are addressed with `tc`.
    pub fn from_default_hex(hex: &str) -> Option<Role> {
        match hex {
            "#050505" => Some(Role::WindowBg),
            "#0a0a0a" => Some(Role::AppBg),
            "#0d0d0d" => Some(Role::SidebarBg),
            "#101010" => Some(Role::ShellBg),
            "#141414" => Some(Role::Surface),
            "#1a1a1a" => Some(Role::RaisedSoft),
            "#1e1e1e" => Some(Role::Surface2),
            "#2a2a2a" => Some(Role::Selected),
            "#2c2c2c" => Some(Role::BubbleEdit),
            "#171717" => Some(Role::ModalBg),
            "#181818" => Some(Role::TableHead),
            "#1f1f1f" => Some(Role::Border),
            "#2e2e2e" => Some(Role::Border2),
            "#3d3d3d" => Some(Role::Border3),
            "#3a3a3a" => Some(Role::DimBorder),
            "#5c5c61" => Some(Role::Gutter),
            "#f7f7f7" => Some(Role::Text),
            "#ffffff" => Some(Role::TextBright),
            "#a3a3a3" => Some(Role::Text2),
            "#8e8e93" => Some(Role::Text3),
            "#6f6f74" => Some(Role::Muted),
            "#8a8a8a" => Some(Role::MetaBright),
            "#9a9a9a" => Some(Role::MetaBody),
            "#777777" => Some(Role::DateText),
            "#f5a623" => Some(Role::Amber),
            "#ff5f57" => Some(Role::Red),
            "#3ddc84" => Some(Role::Green),
            "#5aa9ff" => Some(Role::Info),
            "#3b82f6" => Some(Role::RailBlue),
            "#7ee0c3" => Some(Role::CodeFg),
            "#8ee6a9" => Some(Role::AddFg),
            "#ff9b95" => Some(Role::DelFg),
            "#5a5a5a" => Some(Role::SwitchOn),
            "#616161" => Some(Role::SwitchOnHover),
            "#f5f5f5" => Some(Role::InverseBg),
            "#111111" => Some(Role::InverseFg),
            "#14b8a633" => Some(Role::RunningTint),
            "#3ddc8426" => Some(Role::SuccessTint),
            "#ff5f5726" => Some(Role::DangerTint),
            "#f5a62326" => Some(Role::WarningTint),
            "#6f6f7426" => Some(Role::MutedTint),
            "#241a08" => Some(Role::WarningSoftBg),
            "#2a1f08" => Some(Role::WarningTagBg),
            "#0f2418" => Some(Role::DiffAddBg),
            "#2b1416" => Some(Role::DiffDelBg),
            "#00000055" => Some(Role::ShadowSm),
            "#00000066" => Some(Role::ShadowMed),
            "#00000088" => Some(Role::ShadowCard),
            "#000000b3" => Some(Role::Scrim),
            "#0a0a0acc" => Some(Role::DropScrim),
            "#1e1e1ecc" => Some(Role::DropPanel),
            _ => None,
        }
    }
}

/// A theme's complete semantic palette. All values are CSS-style hex strings (`#rrggbb` or
/// `#rrggbbaa`).
#[derive(Clone, Copy, Debug)]
pub struct Palette {
    pub window_bg: &'static str,
    pub app_bg: &'static str,
    pub sidebar_bg: &'static str,
    pub shell_bg: &'static str,
    pub surface: &'static str,
    pub raised_soft: &'static str,
    pub surface2: &'static str,
    pub selected: &'static str,
    pub bubble_edit: &'static str,
    pub modal_bg: &'static str,
    pub table_head: &'static str,
    pub border: &'static str,
    pub border2: &'static str,
    pub border3: &'static str,
    pub dim_border: &'static str,
    pub gutter: &'static str,
    pub text: &'static str,
    pub text_bright: &'static str,
    pub text2: &'static str,
    pub text3: &'static str,
    pub muted: &'static str,
    pub meta_bright: &'static str,
    pub meta_body: &'static str,
    pub date_text: &'static str,
    pub amber: &'static str,
    pub red: &'static str,
    pub green: &'static str,
    pub info: &'static str,
    pub rail_blue: &'static str,
    pub code_fg: &'static str,
    pub add_fg: &'static str,
    pub del_fg: &'static str,
    pub switch_on: &'static str,
    pub switch_on_hover: &'static str,
    pub switch_off_track: &'static str,
    pub switch_off_hover: &'static str,
    pub switch_off_border: &'static str,
    pub switch_thumb_top: &'static str,
    pub switch_thumb_bottom: &'static str,
    pub switch_thumb_border: &'static str,
    pub inverse_bg: &'static str,
    pub inverse_fg: &'static str,
    pub on_accent: &'static str,
    pub on_danger: &'static str,
    pub running_tint: &'static str,
    pub success_tint: &'static str,
    pub danger_tint: &'static str,
    pub warning_tint: &'static str,
    pub muted_tint: &'static str,
    pub warning_soft_bg: &'static str,
    pub warning_tag_bg: &'static str,
    pub diff_add_bg: &'static str,
    pub diff_del_bg: &'static str,
    pub shadow_sm: &'static str,
    pub shadow_med: &'static str,
    pub shadow_card: &'static str,
    pub scrim: &'static str,
    pub drop_scrim: &'static str,
    pub drop_panel: &'static str,
}

impl Palette {
    #[inline]
    pub fn get(&self, role: Role) -> &'static str {
        match role {
            Role::WindowBg => self.window_bg,
            Role::AppBg => self.app_bg,
            Role::SidebarBg => self.sidebar_bg,
            Role::ShellBg => self.shell_bg,
            Role::Surface => self.surface,
            Role::RaisedSoft => self.raised_soft,
            Role::Surface2 => self.surface2,
            Role::Selected => self.selected,
            Role::BubbleEdit => self.bubble_edit,
            Role::ModalBg => self.modal_bg,
            Role::TableHead => self.table_head,
            Role::Border => self.border,
            Role::Border2 => self.border2,
            Role::Border3 => self.border3,
            Role::DimBorder => self.dim_border,
            Role::Gutter => self.gutter,
            Role::Text => self.text,
            Role::TextBright => self.text_bright,
            Role::Text2 => self.text2,
            Role::Text3 => self.text3,
            Role::Muted => self.muted,
            Role::MetaBright => self.meta_bright,
            Role::MetaBody => self.meta_body,
            Role::DateText => self.date_text,
            Role::Amber => self.amber,
            Role::Red => self.red,
            Role::Green => self.green,
            Role::Info => self.info,
            Role::RailBlue => self.rail_blue,
            Role::CodeFg => self.code_fg,
            Role::AddFg => self.add_fg,
            Role::DelFg => self.del_fg,
            Role::SwitchOn => self.switch_on,
            Role::SwitchOnHover => self.switch_on_hover,
            Role::SwitchOffTrack => self.switch_off_track,
            Role::SwitchOffHover => self.switch_off_hover,
            Role::SwitchOffBorder => self.switch_off_border,
            Role::SwitchThumbTop => self.switch_thumb_top,
            Role::SwitchThumbBottom => self.switch_thumb_bottom,
            Role::SwitchThumbBorder => self.switch_thumb_border,
            Role::InverseBg => self.inverse_bg,
            Role::InverseFg => self.inverse_fg,
            Role::OnAccent => self.on_accent,
            Role::OnDanger => self.on_danger,
            Role::RunningTint => self.running_tint,
            Role::SuccessTint => self.success_tint,
            Role::DangerTint => self.danger_tint,
            Role::WarningTint => self.warning_tint,
            Role::MutedTint => self.muted_tint,
            Role::WarningSoftBg => self.warning_soft_bg,
            Role::WarningTagBg => self.warning_tag_bg,
            Role::DiffAddBg => self.diff_add_bg,
            Role::DiffDelBg => self.diff_del_bg,
            Role::ShadowSm => self.shadow_sm,
            Role::ShadowMed => self.shadow_med,
            Role::ShadowCard => self.shadow_card,
            Role::Scrim => self.scrim,
            Role::DropScrim => self.drop_scrim,
            Role::DropPanel => self.drop_panel,
        }
    }
}

pub struct Theme {
    /// Stable id saved in `desktop.json`.
    pub id: &'static str,
    /// Display name on the theme card.
    pub name: &'static str,
    pub dark: bool,
    pub palette: Palette,
}

/// One table of themes. Order defines the grid; index 0 is the default.
pub static THEMES: [Theme; 13] = [
    // // Default: the app's original tokens from main.rs (unchanged, pixel-identical).
    Theme {
        id: "default",
        name: "Default",
        dark: true,
        palette: Palette {
            window_bg: "#050505",
            app_bg: "#0a0a0a",
            sidebar_bg: "#0d0d0d",
            shell_bg: "#101010",
            surface: "#141414",
            raised_soft: "#1a1a1a",
            surface2: "#1e1e1e",
            selected: "#2a2a2a",
            bubble_edit: "#2c2c2c",
            modal_bg: "#171717",
            table_head: "#181818",
            border: "#1f1f1f",
            border2: "#2e2e2e",
            border3: "#3d3d3d",
            dim_border: "#3a3a3a",
            gutter: "#5c5c61",
            text: "#f7f7f7",
            text_bright: "#ffffff",
            text2: "#a3a3a3",
            text3: "#8e8e93",
            muted: "#6f6f74",
            meta_bright: "#8a8a8a",
            meta_body: "#9a9a9a",
            date_text: "#777777",
            amber: "#f5a623",
            red: "#ff5f57",
            green: "#3ddc84",
            info: "#5aa9ff",
            rail_blue: "#3b82f6",
            code_fg: "#7ee0c3",
            add_fg: "#8ee6a9",
            del_fg: "#ff9b95",
            switch_on: "#5a5a5a",
            switch_on_hover: "#616161",
            switch_off_track: "#1e1e1e",
            switch_off_hover: "#2a2a2a",
            switch_off_border: "#2e2e2e",
            switch_thumb_top: "#f7f7f7",
            switch_thumb_bottom: "#a3a3a3",
            switch_thumb_border: "#2e2e2e",
            inverse_bg: "#f5f5f5",
            inverse_fg: "#111111",
            on_accent: "#0a0a0a",
            on_danger: "#0a0a0a",
            running_tint: "#14b8a633",
            success_tint: "#3ddc8426",
            danger_tint: "#ff5f5726",
            warning_tint: "#f5a62326",
            muted_tint: "#6f6f7426",
            warning_soft_bg: "#241a08",
            warning_tag_bg: "#2a1f08",
            diff_add_bg: "#0f2418",
            diff_del_bg: "#2b1416",
            shadow_sm: "#00000055",
            shadow_med: "#00000066",
            shadow_card: "#00000088",
            scrim: "#000000b3",
            drop_scrim: "#0a0a0acc",
            drop_panel: "#1e1e1ecc",
        },
    },
    // // Tokyo Night (Night): folke/tokyonight.nvim lua/tokyonight/colors/{storm,night}.lua
    // https://github.com/folke/tokyonight.nvim — surfaces/muted steps blended from those anchors; contrast-tuned.
    Theme {
        id: "tokyonight",
        name: "Tokyo Night",
        dark: true,
        palette: Palette {
            window_bg: "#0c0e14",
            app_bg: "#16161e",
            sidebar_bg: "#181925",
            shell_bg: "#1a1b26",
            surface: "#1f2335",
            raised_soft: "#22263a",
            surface2: "#292e42",
            selected: "#343b58",
            bubble_edit: "#3a415f",
            modal_bg: "#16161e",
            table_head: "#1c1f2e",
            border: "#1f2335",
            border2: "#292e42",
            border3: "#3b4261",
            dim_border: "#3b4261",
            gutter: "#606894",
            text: "#c0caf5",
            text_bright: "#ffffff",
            text2: "#a9b1d6",
            text3: "#8f97c0",
            muted: "#7880aa",
            meta_bright: "#a9b1d6",
            meta_body: "#9aa2ca",
            date_text: "#8f97c0",
            amber: "#e0af68",
            red: "#f77990",
            green: "#9ece6a",
            info: "#7aa2f7",
            rail_blue: "#7aa2f7",
            code_fg: "#73daca",
            add_fg: "#9ece6a",
            del_fg: "#f7768e",
            switch_on: "#3b4261",
            switch_on_hover: "#444c70",
            switch_off_track: "#292e42",
            switch_off_hover: "#343b58",
            switch_off_border: "#292e42",
            switch_thumb_top: "#e0e6ff",
            switch_thumb_bottom: "#c0caf5",
            switch_thumb_border: "#3b4261",
            inverse_bg: "#c0caf5",
            inverse_fg: "#16161e",
            on_accent: "#0a0a0a",
            on_danger: "#0a0a0a",
            running_tint: "#7aa2f733",
            success_tint: "#9ece6a26",
            danger_tint: "#f7768e26",
            warning_tint: "#e0af6826",
            muted_tint: "#7880aa26",
            warning_soft_bg: "#322d2e",
            warning_tag_bg: "#3e3632",
            diff_add_bg: "#2c3430",
            diff_del_bg: "#392835",
            shadow_sm: "#00000055",
            shadow_med: "#00000066",
            shadow_card: "#00000088",
            scrim: "#000000b3",
            drop_scrim: "#0c0e14cc",
            drop_panel: "#1f2335e6",
        },
    },
    // // Everforest Dark (medium): sainnhe/everforest autoload/everforest.vim (palette)
    // https://github.com/sainnhe/everforest — medium bg/grey/colour anchors; red/blue adjusted for contrast.
    Theme {
        id: "everforest-dark",
        name: "Everforest Dark",
        dark: true,
        palette: Palette {
            window_bg: "#232a2e",
            app_bg: "#283033",
            sidebar_bg: "#2a3236",
            shell_bg: "#2d353b",
            surface: "#343f44",
            raised_soft: "#303b40",
            surface2: "#3d484d",
            selected: "#475258",
            bubble_edit: "#4c585d",
            modal_bg: "#293136",
            table_head: "#323d42",
            border: "#3a454a",
            border2: "#475258",
            border3: "#56635f",
            dim_border: "#4f585e",
            gutter: "#7d897e",
            text: "#d6cab0",
            text_bright: "#f3ecda",
            text2: "#b6b7a2",
            text3: "#9da9a0",
            muted: "#8d998f",
            meta_bright: "#b6b7a2",
            meta_body: "#adb7ab",
            date_text: "#9da9a0",
            amber: "#dbbc7f",
            red: "#eeaaab",
            green: "#a7c080",
            info: "#7fbbb3",
            rail_blue: "#7fbbb3",
            code_fg: "#83c092",
            add_fg: "#aec58a",
            del_fg: "#ec9c9e",
            switch_on: "#475258",
            switch_on_hover: "#4f585e",
            switch_off_track: "#3d484d",
            switch_off_hover: "#475258",
            switch_off_border: "#3d484d",
            switch_thumb_top: "#f3ecda",
            switch_thumb_bottom: "#d3c6aa",
            switch_thumb_border: "#56635f",
            inverse_bg: "#d3c6aa",
            inverse_fg: "#2d353b",
            on_accent: "#0a0a0a",
            on_danger: "#0a0a0a",
            running_tint: "#7fbbb333",
            success_tint: "#a7c08026",
            danger_tint: "#e67e8026",
            warning_tint: "#dbbc7f26",
            muted_tint: "#8d998f26",
            warning_soft_bg: "#423f35",
            warning_tag_bg: "#4d4c43",
            diff_add_bg: "#425047",
            diff_del_bg: "#514045",
            shadow_sm: "#00000055",
            shadow_med: "#00000066",
            shadow_card: "#00000088",
            scrim: "#000000b3",
            drop_scrim: "#232a2ecc",
            drop_panel: "#343f44e6",
        },
    },
    // // Everforest Light (medium): sainnhe/everforest autoload/everforest.vim (palette)
    // https://github.com/sainnhe/everforest — bg/red/yellow/green/aqua/blue anchors; semantic text darkened for contrast.
    Theme {
        id: "everforest-light",
        name: "Everforest Light",
        dark: false,
        palette: Palette {
            window_bg: "#efebd4",
            app_bg: "#f4f0d9",
            sidebar_bg: "#f1edd7",
            shell_bg: "#fdf6e3",
            surface: "#fffdf4",
            raised_soft: "#f4f0d9",
            surface2: "#efebd4",
            selected: "#e6e2cc",
            bubble_edit: "#ddd8c3",
            modal_bg: "#faf4df",
            table_head: "#f4f0d9",
            border: "#e0dcc7",
            border2: "#cfc9b0",
            border3: "#bdc3af",
            dim_border: "#bdc3af",
            gutter: "#7e8a80",
            text: "#4f5e65",
            text_bright: "#2f3c42",
            text2: "#5c6a72",
            text3: "#6f7c73",
            muted: "#748075",
            meta_bright: "#5c6a72",
            meta_body: "#606c66",
            date_text: "#6f7c73",
            amber: "#875f00",
            red: "#bd312b",
            green: "#587000",
            info: "#1f6f9e",
            rail_blue: "#1f6f9e",
            code_fg: "#1b7357",
            add_fg: "#587000",
            del_fg: "#b52d2d",
            switch_on: "#35443f",
            switch_on_hover: "#2a3632",
            switch_off_track: "#566258",
            switch_off_hover: "#4b564d",
            switch_off_border: "#4b564d",
            switch_thumb_top: "#ffffff",
            switch_thumb_bottom: "#e9e5d6",
            switch_thumb_border: "#8c988d",
            inverse_bg: "#3f4d54",
            inverse_fg: "#fdf6e3",
            on_accent: "#0a0a0a",
            on_danger: "#ffffff",
            running_tint: "#1f6f9e33",
            success_tint: "#58700026",
            danger_tint: "#bf312b26",
            warning_tint: "#8a610026",
            muted_tint: "#74807526",
            warning_soft_bg: "#faedcd",
            warning_tag_bg: "#f4e3bb",
            diff_add_bg: "#f0f1d2",
            diff_del_bg: "#fde3da",
            shadow_sm: "#00000022",
            shadow_med: "#0000002e",
            shadow_card: "#0000003d",
            scrim: "#00000066",
            drop_scrim: "#00000040",
            drop_panel: "#fffdf4f2",
        },
    },
    // // Catppuccin Mocha: catppuccin/palette palette.json (official palette, v1.8.0)
    // https://github.com/catppuccin/palette — base/mantle/crust/surface/text/colour anchors.
    Theme {
        id: "catppuccin-mocha",
        name: "Catppuccin Mocha",
        dark: true,
        palette: Palette {
            window_bg: "#11111b",
            app_bg: "#181825",
            sidebar_bg: "#1b1b29",
            shell_bg: "#1e1e2e",
            surface: "#262739",
            raised_soft: "#313244",
            surface2: "#36384c",
            selected: "#45475a",
            bubble_edit: "#4e5066",
            modal_bg: "#1b1b2a",
            table_head: "#292a3c",
            border: "#313244",
            border2: "#3b3d52",
            border3: "#585b70",
            dim_border: "#4b4d63",
            gutter: "#7f849c",
            text: "#cdd6f4",
            text_bright: "#e9edff",
            text2: "#bac2de",
            text3: "#a6adc8",
            muted: "#9299b3",
            meta_bright: "#bac2de",
            meta_body: "#a6adc8",
            date_text: "#9aa1bc",
            amber: "#f9e2af",
            red: "#f491ac",
            green: "#a6e3a1",
            info: "#89b4fa",
            rail_blue: "#89b4fa",
            code_fg: "#94e2d5",
            add_fg: "#a6e3a1",
            del_fg: "#f38ba8",
            switch_on: "#3b3d52",
            switch_on_hover: "#45475a",
            switch_off_track: "#313244",
            switch_off_hover: "#3b3d52",
            switch_off_border: "#313244",
            switch_thumb_top: "#e9edff",
            switch_thumb_bottom: "#bac2de",
            switch_thumb_border: "#585b70",
            inverse_bg: "#cdd6f4",
            inverse_fg: "#1e1e2e",
            on_accent: "#0a0a0a",
            on_danger: "#0a0a0a",
            running_tint: "#89b4fa33",
            success_tint: "#a6e3a126",
            danger_tint: "#f38ba826",
            warning_tint: "#f9e2af26",
            muted_tint: "#9299b326",
            warning_soft_bg: "#38363d",
            warning_tag_bg: "#454145",
            diff_add_bg: "#313a3e",
            diff_del_bg: "#3c2d3f",
            shadow_sm: "#00000055",
            shadow_med: "#00000066",
            shadow_card: "#00000088",
            scrim: "#000000b3",
            drop_scrim: "#11111bcc",
            drop_panel: "#313244e6",
        },
    },
    // // Catppuccin Latte: catppuccin/palette palette.json (official palette, v1.8.0)
    // https://github.com/catppuccin/palette — base/mantle/crust/surface/text/colour anchors.
    Theme {
        id: "catppuccin-latte",
        name: "Catppuccin Latte",
        dark: false,
        palette: Palette {
            window_bg: "#dce0e8",
            app_bg: "#e9ecf2",
            sidebar_bg: "#e4e8f0",
            shell_bg: "#eff1f5",
            surface: "#f8f9fc",
            raised_soft: "#e6e9ef",
            surface2: "#dce0e8",
            selected: "#ccd0da",
            bubble_edit: "#c0c4d0",
            modal_bg: "#f2f4f8",
            table_head: "#e6e9ef",
            border: "#bcc0cc",
            border2: "#acb0be",
            border3: "#8c8fa1",
            dim_border: "#9ca0b0",
            gutter: "#6c6f85",
            text: "#4c4f69",
            text_bright: "#232536",
            text2: "#5c5f77",
            text3: "#6c6f85",
            muted: "#63667d",
            meta_bright: "#5c5f77",
            meta_body: "#5f6278",
            date_text: "#5c5f77",
            amber: "#8a5a00",
            red: "#b31d38",
            green: "#2c7821",
            info: "#1a56c4",
            rail_blue: "#1a56c4",
            code_fg: "#0f6e6b",
            add_fg: "#2c7821",
            del_fg: "#b4233a",
            switch_on: "#34374c",
            switch_on_hover: "#232536",
            switch_off_track: "#696d80",
            switch_off_hover: "#5b5f72",
            switch_off_border: "#55596b",
            switch_thumb_top: "#ffffff",
            switch_thumb_bottom: "#e2e5ee",
            switch_thumb_border: "#9a9eb0",
            inverse_bg: "#34374c",
            inverse_fg: "#ffffff",
            on_accent: "#0a0a0a",
            on_danger: "#ffffff",
            running_tint: "#1a56c433",
            success_tint: "#2d7a2226",
            danger_tint: "#b31d3826",
            warning_tint: "#8a5a0026",
            muted_tint: "#63667d26",
            warning_soft_bg: "#fbefd8",
            warning_tag_bg: "#f6e3ba",
            diff_add_bg: "#e8f2e4",
            diff_del_bg: "#fbe3e6",
            shadow_sm: "#00000022",
            shadow_med: "#0000002e",
            shadow_card: "#0000003d",
            scrim: "#00000066",
            drop_scrim: "#00000040",
            drop_panel: "#f8f9fcf2",
        },
    },
    // // Gruvbox Dark (medium): morhetz/gruvbox colors/gruvbox.vim (palette)
    // https://github.com/morhetz/gruvbox — dark0-4/light0-4/bright_* anchors; red contrast-tuned.
    Theme {
        id: "gruvbox-dark",
        name: "Gruvbox Dark",
        dark: true,
        palette: Palette {
            window_bg: "#1d2021",
            app_bg: "#232323",
            sidebar_bg: "#252423",
            shell_bg: "#282828",
            surface: "#32302f",
            raised_soft: "#353231",
            surface2: "#3c3836",
            selected: "#504945",
            bubble_edit: "#4a4340",
            modal_bg: "#2c2a29",
            table_head: "#302e2d",
            border: "#3c3836",
            border2: "#504945",
            border3: "#665c54",
            dim_border: "#5a514c",
            gutter: "#928374",
            text: "#ebdbb2",
            text_bright: "#ffffff",
            text2: "#d5c4a1",
            text3: "#bdae93",
            muted: "#a89984",
            meta_bright: "#d5c4a1",
            meta_body: "#c7b79c",
            date_text: "#bdae93",
            amber: "#fabd2f",
            red: "#ff897e",
            green: "#b8bb26",
            info: "#83a598",
            rail_blue: "#83a598",
            code_fg: "#8ec07c",
            add_fg: "#b8bb26",
            del_fg: "#ff6b5e",
            switch_on: "#504945",
            switch_on_hover: "#5a514c",
            switch_off_track: "#3c3836",
            switch_off_hover: "#504945",
            switch_off_border: "#3c3836",
            switch_thumb_top: "#fbf1c7",
            switch_thumb_bottom: "#ebdbb2",
            switch_thumb_border: "#665c54",
            inverse_bg: "#fbf1c7",
            inverse_fg: "#282828",
            on_accent: "#0a0a0a",
            on_danger: "#0a0a0a",
            running_tint: "#83a59833",
            success_tint: "#b8bb2626",
            danger_tint: "#ff6b5e26",
            warning_tint: "#fabd2f26",
            muted_tint: "#a8998426",
            warning_soft_bg: "#363226",
            warning_tag_bg: "#454030",
            diff_add_bg: "#2f3928",
            diff_del_bg: "#432a28",
            shadow_sm: "#00000055",
            shadow_med: "#00000066",
            shadow_card: "#00000088",
            scrim: "#000000b3",
            drop_scrim: "#1d2021cc",
            drop_panel: "#32302fe6",
        },
    },
    // // Nord: nordtheme/nord src/nord.scss (nord0..nord15 official palette)
    // https://github.com/nordtheme/nord — polar night/snow storm/frost/aurora anchors.
    Theme {
        id: "nord",
        name: "Nord",
        dark: true,
        palette: Palette {
            window_bg: "#292e39",
            app_bg: "#2e3440",
            sidebar_bg: "#313845",
            shell_bg: "#343b48",
            surface: "#3b4252",
            raised_soft: "#383f4e",
            surface2: "#434c5e",
            selected: "#4c566a",
            bubble_edit: "#525c71",
            modal_bg: "#303744",
            table_head: "#3b4252",
            border: "#434c5e",
            border2: "#4c566a",
            border3: "#5e6b82",
            dim_border: "#515d73",
            gutter: "#7b88a1",
            text: "#d8dee9",
            text_bright: "#eceff4",
            text2: "#c2cadb",
            text3: "#a3afc4",
            muted: "#8e9bb2",
            meta_bright: "#c2cadb",
            meta_body: "#b3bdd1",
            date_text: "#a3afc4",
            amber: "#ebcb8b",
            red: "#e89ca3",
            green: "#a3be8c",
            info: "#88c0d0",
            rail_blue: "#88c0d0",
            code_fg: "#8fbcbb",
            add_fg: "#a3be8c",
            del_fg: "#e799a0",
            switch_on: "#434c5e",
            switch_on_hover: "#4c566a",
            switch_off_track: "#3b4252",
            switch_off_hover: "#434c5e",
            switch_off_border: "#434c5e",
            switch_thumb_top: "#eceff4",
            switch_thumb_bottom: "#d8dee9",
            switch_thumb_border: "#4c566a",
            inverse_bg: "#d8dee9",
            inverse_fg: "#2e3440",
            on_accent: "#0a0a0a",
            on_danger: "#0a0a0a",
            running_tint: "#88c0d033",
            success_tint: "#a3be8c26",
            danger_tint: "#e07b8326",
            warning_tint: "#ebcb8b26",
            muted_tint: "#8e9bb226",
            warning_soft_bg: "#3b3d3c",
            warning_tag_bg: "#474340",
            diff_add_bg: "#36403b",
            diff_del_bg: "#43363d",
            shadow_sm: "#00000055",
            shadow_med: "#00000066",
            shadow_card: "#00000088",
            scrim: "#000000b3",
            drop_scrim: "#292e39cc",
            drop_panel: "#3b4252e6",
        },
    },
    // // Dracula: dracula/dracula-theme README colour palette (official spec)
    // https://github.com/dracula/dracula-theme#color-palette-oss — bg/current line/fg/comment/colour anchors.
    Theme {
        id: "dracula",
        name: "Dracula",
        dark: true,
        palette: Palette {
            window_bg: "#20212b",
            app_bg: "#242530",
            sidebar_bg: "#262733",
            shell_bg: "#282a36",
            surface: "#303241",
            raised_soft: "#2c2e3b",
            surface2: "#3a3c4e",
            selected: "#44475a",
            bubble_edit: "#4a4d62",
            modal_bg: "#21222c",
            table_head: "#343746",
            border: "#3a3c4e",
            border2: "#44475a",
            border3: "#5a5e78",
            dim_border: "#4a4d63",
            gutter: "#7c88b8",
            text: "#f8f8f2",
            text_bright: "#ffffff",
            text2: "#c8cbe0",
            text3: "#a3a8c8",
            muted: "#8f94b6",
            meta_bright: "#c8cbe0",
            meta_body: "#b4b8d3",
            date_text: "#a3a8c8",
            amber: "#f1fa8c",
            red: "#ff9595",
            green: "#50fa7b",
            info: "#8be9fd",
            rail_blue: "#8be9fd",
            code_fg: "#8be9fd",
            add_fg: "#50fa7b",
            del_fg: "#ff7575",
            switch_on: "#44475a",
            switch_on_hover: "#4c4f63",
            switch_off_track: "#343746",
            switch_off_hover: "#44475a",
            switch_off_border: "#343746",
            switch_thumb_top: "#ffffff",
            switch_thumb_bottom: "#f8f8f2",
            switch_thumb_border: "#5a5e78",
            inverse_bg: "#f8f8f2",
            inverse_fg: "#282a36",
            on_accent: "#0a0a0a",
            on_danger: "#0a0a0a",
            running_tint: "#8be9fd33",
            success_tint: "#50fa7b26",
            danger_tint: "#ff6b6b26",
            warning_tint: "#f1fa8c26",
            muted_tint: "#8f94b626",
            warning_soft_bg: "#3b3a34",
            warning_tag_bg: "#484635",
            diff_add_bg: "#2f4033",
            diff_del_bg: "#452f37",
            shadow_sm: "#00000055",
            shadow_med: "#00000066",
            shadow_card: "#00000088",
            scrim: "#000000b3",
            drop_scrim: "#20212bcc",
            drop_panel: "#303241e6",
        },
    },
    // // Rosé Pine (main): rose-pine/neovim lua/rose-pine/palette.lua (official organisation port)
    // https://github.com/rose-pine/neovim — base/surface/overlay/text/colour anchors.
    Theme {
        id: "rose-pine",
        name: "Rosé Pine",
        dark: true,
        palette: Palette {
            window_bg: "#16141f",
            app_bg: "#191724",
            sidebar_bg: "#1c1a2a",
            shell_bg: "#1f1d2e",
            surface: "#26233a",
            raised_soft: "#21202e",
            surface2: "#2b283f",
            selected: "#403d52",
            bubble_edit: "#46435a",
            modal_bg: "#1f1d2e",
            table_head: "#242132",
            border: "#2b283f",
            border2: "#33304a",
            border3: "#524f67",
            dim_border: "#403d52",
            gutter: "#7f7a99",
            text: "#e0def4",
            text_bright: "#ffffff",
            text2: "#c3bfd9",
            text3: "#908caa",
            muted: "#837e9d",
            meta_bright: "#c3bfd9",
            meta_body: "#b0acc9",
            date_text: "#908caa",
            amber: "#f6c177",
            red: "#f092ac",
            green: "#95b1ac",
            info: "#9ccfd8",
            rail_blue: "#9ccfd8",
            code_fg: "#ebbcba",
            add_fg: "#95b1ac",
            del_fg: "#ec7596",
            switch_on: "#403d52",
            switch_on_hover: "#4a4660",
            switch_off_track: "#2b283f",
            switch_off_hover: "#403d52",
            switch_off_border: "#2b283f",
            switch_thumb_top: "#ffffff",
            switch_thumb_bottom: "#e0def4",
            switch_thumb_border: "#524f67",
            inverse_bg: "#e0def4",
            inverse_fg: "#191724",
            on_accent: "#0a0a0a",
            on_danger: "#0a0a0a",
            running_tint: "#9ccfd833",
            success_tint: "#95b1ac26",
            danger_tint: "#eb6f9226",
            warning_tint: "#f6c17726",
            muted_tint: "#837e9d26",
            warning_soft_bg: "#3a3035",
            warning_tag_bg: "#484039",
            diff_add_bg: "#2c3a3b",
            diff_del_bg: "#422d3d",
            shadow_sm: "#00000055",
            shadow_med: "#00000066",
            shadow_card: "#00000088",
            scrim: "#000000b3",
            drop_scrim: "#16141fcc",
            drop_panel: "#26233ae6",
        },
    },
    // // Kanagawa (wave): rebelot/kanagawa.nvim lua/kanagawa/{colors,themes}.lua (official palette)
    // https://github.com/rebelot/kanagawa.nvim — sumiInk/fuji/grey/colour anchors; red/code adjusted for contrast.
    Theme {
        id: "kanagawa",
        name: "Kanagawa",
        dark: true,
        palette: Palette {
            window_bg: "#16161d",
            app_bg: "#181820",
            sidebar_bg: "#1a1a22",
            shell_bg: "#1f1f28",
            surface: "#2a2a37",
            raised_soft: "#242431",
            surface2: "#363646",
            selected: "#44455c",
            bubble_edit: "#4a4c62",
            modal_bg: "#1b1b24",
            table_head: "#23232f",
            border: "#2d2d3a",
            border2: "#363646",
            border3: "#54546d",
            dim_border: "#45465a",
            gutter: "#727169",
            text: "#dcd7ba",
            text_bright: "#f2eed5",
            text2: "#c8c093",
            text3: "#a6a38f",
            muted: "#8f8d82",
            meta_bright: "#c8c093",
            meta_body: "#b5b19d",
            date_text: "#9a9788",
            amber: "#e6c384",
            red: "#ee9ca5",
            green: "#98bb6c",
            info: "#7e9cd8",
            rail_blue: "#7e9cd8",
            code_fg: "#8fb8b0",
            add_fg: "#98bb6c",
            del_fg: "#e66e7c",
            switch_on: "#363646",
            switch_on_hover: "#44455c",
            switch_off_track: "#2a2a37",
            switch_off_hover: "#363646",
            switch_off_border: "#363646",
            switch_thumb_top: "#f2eed5",
            switch_thumb_bottom: "#dcd7ba",
            switch_thumb_border: "#54546d",
            inverse_bg: "#dcd7ba",
            inverse_fg: "#1f1f28",
            on_accent: "#0a0a0a",
            on_danger: "#0a0a0a",
            running_tint: "#7e9cd833",
            success_tint: "#98bb6c26",
            danger_tint: "#e4687626",
            warning_tint: "#e6c38426",
            muted_tint: "#8f8d8226",
            warning_soft_bg: "#35322b",
            warning_tag_bg: "#49443c",
            diff_add_bg: "#2b3328",
            diff_del_bg: "#43242b",
            shadow_sm: "#00000055",
            shadow_med: "#00000066",
            shadow_card: "#00000088",
            scrim: "#000000b3",
            drop_scrim: "#16161dcc",
            drop_panel: "#2a2a37e6",
        },
    },
    // // One Dark: atom/one-dark-syntax styles/colors.less (official HSL formulas, converted to sRGB hex)
    // https://github.com/atom/one-dark-syntax — bg/foreground/mono/colour anchors; contrast-tuned.
    Theme {
        id: "one-dark",
        name: "One Dark",
        dark: true,
        palette: Palette {
            window_bg: "#1b1d23",
            app_bg: "#21252b",
            sidebar_bg: "#1d2025",
            shell_bg: "#282c34",
            surface: "#2d313a",
            raised_soft: "#353b45",
            surface2: "#313740",
            selected: "#3e4451",
            bubble_edit: "#3c424e",
            modal_bg: "#1f2228",
            table_head: "#2b3038",
            border: "#2e343c",
            border2: "#323842",
            border3: "#555d6d",
            dim_border: "#484e5b",
            gutter: "#6a7181",
            text: "#abb2bf",
            text_bright: "#ffffff",
            text2: "#a3a9b5",
            text3: "#8790a1",
            muted: "#7b8598",
            meta_bright: "#9fa5b2",
            meta_body: "#a3a9b6",
            date_text: "#7e889a",
            amber: "#e2c08d",
            red: "#f1a0a7",
            green: "#73c990",
            info: "#61afef",
            rail_blue: "#61afef",
            code_fg: "#56b6c2",
            add_fg: "#98c379",
            del_fg: "#ed848d",
            switch_on: "#4c5361",
            switch_on_hover: "#5a6272",
            switch_off_track: "#3d424d",
            switch_off_hover: "#3e4451",
            switch_off_border: "#4c5361",
            switch_thumb_top: "#ffffff",
            switch_thumb_bottom: "#abb2bf",
            switch_thumb_border: "#676f7e",
            inverse_bg: "#abb2bf",
            inverse_fg: "#282c34",
            on_accent: "#0a0a0a",
            on_danger: "#0a0a0a",
            running_tint: "#61afef33",
            success_tint: "#73c99026",
            danger_tint: "#eb707a26",
            warning_tint: "#e2c08d26",
            muted_tint: "#707a8f26",
            warning_soft_bg: "#3e3e3f",
            warning_tag_bg: "#494744",
            diff_add_bg: "#324241",
            diff_del_bg: "#43363e",
            shadow_sm: "#00000055",
            shadow_med: "#00000066",
            shadow_card: "#00000088",
            scrim: "#000000b3",
            drop_scrim: "#282c34cc",
            drop_panel: "#353b45e6",
        },
    },
    // // Solarized Dark: altercation/solarized README canonical 16-colour palette (base03..base3 + accents)
    // https://github.com/altercation/solarized — dark base03/base02/text base0/base1 and accent anchors; contrast-tuned.
    Theme {
        id: "solarized-dark",
        name: "Solarized Dark",
        dark: true,
        palette: Palette {
            window_bg: "#001c23",
            app_bg: "#00212a",
            sidebar_bg: "#002630",
            shell_bg: "#002b36",
            surface: "#073642",
            raised_soft: "#0b3b48",
            surface2: "#0e4250",
            selected: "#135162",
            bubble_edit: "#185b6c",
            modal_bg: "#042f3a",
            table_head: "#093945",
            border: "#0c3e4b",
            border2: "#14505f",
            border3: "#1e6272",
            dim_border: "#185664",
            gutter: "#6b8189",
            text: "#c1c9c9",
            text_bright: "#c5d0d0",
            text2: "#9ca9ab",
            text3: "#7c9199",
            muted: "#758a92",
            meta_bright: "#839496",
            meta_body: "#99a9af",
            date_text: "#758a92",
            amber: "#cfa625",
            red: "#f58f8b",
            green: "#a3b800",
            info: "#4aa3e8",
            rail_blue: "#4aa3e8",
            code_fg: "#3fb7ab",
            add_fg: "#a3b800",
            del_fg: "#f37672",
            switch_on: "#14505f",
            switch_on_hover: "#1e6272",
            switch_off_track: "#0e4250",
            switch_off_hover: "#14505f",
            switch_off_border: "#14505f",
            switch_thumb_top: "#eee8d5",
            switch_thumb_bottom: "#93a1a1",
            switch_thumb_border: "#1e6272",
            inverse_bg: "#93a1a1",
            inverse_fg: "#002b36",
            on_accent: "#0a0a0a",
            on_danger: "#0a0a0a",
            running_tint: "#4aa3e833",
            success_tint: "#a3b80026",
            danger_tint: "#f05a5526",
            warning_tint: "#c99b0a26",
            muted_tint: "#6f858d26",
            warning_soft_bg: "#3a3320",
            warning_tag_bg: "#464023",
            diff_add_bg: "#223c2c",
            diff_del_bg: "#3d2a2a",
            shadow_sm: "#00000055",
            shadow_med: "#00000066",
            shadow_card: "#00000088",
            scrim: "#000000b3",
            drop_scrim: "#001c23cc",
            drop_panel: "#073642e6",
        },
    },
];

/// Default palette (index 0), used for the pixel-identical default look.
pub const DEFAULT_THEME_ID: &str = "default";
pub const DEFAULT_SCALE: f32 = 1.0;
pub const DEFAULT_TEXT_SIZE: f32 = 1.0;
/// Scale steps 80%..150% (inclusive) — Rune's own UI zoom.
pub const SCALE_STEPS: [f32; 6] = [0.8, 0.9, 1.0, 1.1, 1.25, 1.5];
/// Text-size steps around 100% (affects message/composer/general text and row heights, not zoom).
pub const TEXT_SIZE_STEPS: [f32; 6] = [0.9, 0.95, 1.0, 1.05, 1.1, 1.2];

/// Parsed colours for every theme × role, built once on first use. `Color` is parsed once; palette
/// lookups are then a table index with no lock or allocation on the render hot path.
type ColorTable = Vec<[Color; Role::COUNT]>;

fn color_table() -> &'static ColorTable {
    static TABLE: OnceLock<ColorTable> = OnceLock::new();
    TABLE.get_or_init(|| {
        THEMES
            .iter()
            .map(|t| {
                let mut row = [Color::WHITE; Role::COUNT];
                for role in Role::ALL {
                    row[role.index()] = color::hex(t.palette.get(role)).unwrap_or(Color::WHITE);
                }
                row
            })
            .collect()
    })
}

thread_local! {
    static ACTIVE_THEME: Cell<usize> = const { Cell::new(0) };
    static TEXT_SCALE: Cell<f32> = const { Cell::new(DEFAULT_TEXT_SIZE) };
    /// Width cushion for tables/pills wider than Inter at the default size (mono/installed fonts,
    /// larger text). Exactly 1.0 for the default appearance so the default layout stays identical.
    static LAYOUT_FACTOR: Cell<f32> = const { Cell::new(1.0) };
    /// Non-theme colours (wot accents, avatar art, provider marks, QR ink, fixed shadows) parsed
    /// once per thread. No mutex; lookups borrow the &str without allocating.
    static FIXED: RefCell<HashMap<String, Color>> = RefCell::new(HashMap::new());
}

/// Select the active palette and text scale for this thread's view build. Called at the top of
/// every `view` before any element reads `c()` or `body()`.
pub fn activate(app: &Appearance) {
    let idx = theme_index(&app.theme);
    ACTIVE_THEME.with(|t| t.set(idx));
    TEXT_SCALE.with(|s| s.set(app.text_size));
    let base = if app.ui_font == FontChoice::Default && app.code_font == FontChoice::Default {
        1.0
    } else {
        1.2
    };
    let factor = if base <= 1.0 && app.text_size <= 1.0 {
        1.0
    } else {
        (base * app.text_size.max(1.0)).max(1.0)
    };
    LAYOUT_FACTOR.with(|f| f.set(factor));
}

/// Horizontal width cushion for table columns and action pills under wider monospace/installed
/// fonts and larger text. 1.0 for the default appearance (keeping its layout pixel-identical).
#[inline]
pub fn layout_factor() -> f32 {
    LAYOUT_FACTOR.with(Cell::get)
}

/// Current text-size multiplier (set by `activate`; default 1.0).
#[inline]
pub fn text_scale() -> f32 {
    TEXT_SCALE.with(Cell::get)
}

/// Index of a theme id, falling back to the default theme for unknown/invalid ids.
pub fn theme_index(id: &str) -> usize {
    THEMES.iter().position(|t| t.id == id).unwrap_or(0)
}

/// Index of the active palette (set by `activate`).
#[inline]
pub fn active_theme() -> usize {
    ACTIVE_THEME.with(Cell::get)
}

/// A role's colour in a specific theme (used by theme preview cards and tests).
#[inline]
pub fn color_for(theme_idx: usize, role: Role) -> Color {
    color_table()[theme_idx.min(THEMES.len() - 1)][role.index()]
}

/// Active theme's colour for a semantic role. Used for roles whose default hex collides with
/// another role (switch internals and on-accent ink).
#[inline]
pub fn tc(role: Role) -> Color {
    color_for(active_theme(), role)
}

/// Resolve a palette role from a default-token hex string in the active theme.
#[inline]
pub fn lookup_theme_hex(hex: &str) -> Option<Color> {
    Role::from_default_hex(hex).map(tc)
}

/// Fixed (theme-independent) parsed colour for wot accents, avatar artwork, provider marks and
/// other colours that must not follow themes. Cached per thread; no lock, no allocation on hits.
pub fn fixed(hex: &str) -> Color {
    FIXED.with(|cache| {
        if let Some(col) = cache.borrow().get(hex) {
            return *col;
        }
        let col = color::hex(hex).unwrap_or(Color::WHITE);
        cache.borrow_mut().insert(hex.to_string(), col);
        col
    })
}

/// WCAG contrast ratio. Rune colours are linear light, so luminance is a weighted sum.
pub fn contrast_ratio(a: Color, b: Color) -> f32 {
    let lum = |c: Color| 0.2126 * c.r + 0.7152 * c.g + 0.0722 * c.b;
    let (a, b) = (lum(a), lum(b));
    (a.max(b) + 0.05) / (a.min(b) + 0.05)
}

/// `accent` as text on the chat background: unchanged where it reads well, else moved towards
/// the text colour until it does (pale accents on light themes, very dark custom ones).
pub fn readable_accent(accent: Color) -> Color {
    let (bg, ink) = (tc(Role::ShellBg), tc(Role::Text));
    (0..=20)
        .map(|step| accent.mix(ink, step as f32 / 20.0))
        .find(|col| contrast_ratio(*col, bg) >= 4.5)
        .unwrap_or(ink)
}

/// Theme-aware colour lookup for existing call sites: default token hex values resolve through
/// the active palette; everything else (unique fixed colours) resolves as a fixed colour.
#[inline]
pub fn c(hex: &str) -> Color {
    match lookup_theme_hex(hex) {
        Some(col) => col,
        None => fixed(hex),
    }
}

// ---------------------------------------------------------------- appearance settings

/// One font picker choice. Installed families are stored by name; resolutions check availability
/// and silently fall back to the default family when a font is missing.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FontChoice {
    Default,
    JetBrainsMono,
    CascadiaMono,
    OpenCodeMono,
    Installed(String),
}

impl FontChoice {
    /// Stored string form in `desktop.json`.
    pub fn stored(&self) -> String {
        match self {
            FontChoice::Default => "default".to_string(),
            FontChoice::JetBrainsMono => "jetbrains-mono".to_string(),
            FontChoice::CascadiaMono => "cascadia-mono".to_string(),
            FontChoice::OpenCodeMono => "opencode-mono".to_string(),
            FontChoice::Installed(name) => format!("family:{name}"),
        }
    }

    /// Parse a stored string; unknown/empty forms return `None` so loading falls back to Default.
    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "default" => Some(FontChoice::Default),
            "jetbrains-mono" => Some(FontChoice::JetBrainsMono),
            "cascadia-mono" => Some(FontChoice::CascadiaMono),
            "opencode-mono" => Some(FontChoice::OpenCodeMono),
            other => other
                .strip_prefix("family:")
                .map(str::trim)
                .filter(|n| !n.is_empty())
                .map(|n| FontChoice::Installed(n.to_string())),
        }
    }
}

/// Complete per-device appearance state persisted in `desktop.json`.
#[derive(Clone, Debug, PartialEq)]
pub struct Appearance {
    pub theme: String,
    pub ui_font: FontChoice,
    pub code_font: FontChoice,
    pub scale: f32,
    pub text_size: f32,
}

impl Default for Appearance {
    fn default() -> Self {
        Self {
            theme: DEFAULT_THEME_ID.to_string(),
            ui_font: FontChoice::Default,
            code_font: FontChoice::Default,
            scale: DEFAULT_SCALE,
            text_size: DEFAULT_TEXT_SIZE,
        }
    }
}

fn snap_to_step(value: f32, steps: &[f32], default: f32) -> f32 {
    if !value.is_finite() {
        return default;
    }
    steps
        .iter()
        .copied()
        .find(|s| (value - *s).abs() < 0.0005)
        .unwrap_or(default)
}

impl Appearance {
    /// Replace invalid values with defaults (unknown theme, malformed fonts, non-step numbers).
    pub fn sanitized(mut self) -> Self {
        let idx = theme_index(&self.theme);
        self.theme = THEMES[idx].id.to_string();
        self.scale = snap_to_step(self.scale, &SCALE_STEPS, DEFAULT_SCALE);
        self.text_size = snap_to_step(self.text_size, &TEXT_SIZE_STEPS, DEFAULT_TEXT_SIZE);
        self
    }

    pub fn is_dark(&self) -> bool {
        THEMES[theme_index(&self.theme)].dark
    }

    pub fn color_scheme(&self) -> rune::ColorScheme {
        if self.is_dark() {
            rune::ColorScheme::Dark
        } else {
            rune::ColorScheme::Light
        }
    }

    pub fn scale_step_down(&self) -> f32 {
        let i = SCALE_STEPS
            .iter()
            .position(|s| (*s - self.scale).abs() < 0.0005)
            .unwrap_or(2);
        SCALE_STEPS[i.saturating_sub(1)]
    }
    pub fn scale_step_up(&self) -> f32 {
        let i = SCALE_STEPS
            .iter()
            .position(|s| (*s - self.scale).abs() < 0.0005)
            .unwrap_or(2);
        SCALE_STEPS[(i + 1).min(SCALE_STEPS.len() - 1)]
    }
    pub fn text_size_step_down(&self) -> f32 {
        let i = TEXT_SIZE_STEPS
            .iter()
            .position(|s| (*s - self.text_size).abs() < 0.0005)
            .unwrap_or(2);
        TEXT_SIZE_STEPS[i.saturating_sub(1)]
    }
    pub fn text_size_step_up(&self) -> f32 {
        let i = TEXT_SIZE_STEPS
            .iter()
            .position(|s| (*s - self.text_size).abs() < 0.0005)
            .unwrap_or(2);
        TEXT_SIZE_STEPS[(i + 1).min(TEXT_SIZE_STEPS.len() - 1)]
    }
}

// ---------------------------------------------------------------- desktop.json persistence

const KEY_THEME: &str = "appearance_theme";
const KEY_UI_FONT: &str = "appearance_ui_font";
const KEY_CODE_FONT: &str = "appearance_code_font";
const KEY_SCALE: &str = "appearance_scale";
const KEY_TEXT_SIZE: &str = "appearance_text_size";

/// Read appearance settings from an already-parsed `desktop.json` map. Missing or invalid values
/// fall back to their defaults; unknown map keys are ignored here and preserved on save.
pub fn load_appearance_from_map(map: &serde_json::Map<String, Value>) -> Appearance {
    let mut a = Appearance::default();
    if let Some(s) = map.get(KEY_THEME).and_then(Value::as_str) {
        a.theme = THEMES[theme_index(s)].id.to_string();
    }
    if let Some(s) = map.get(KEY_UI_FONT).and_then(Value::as_str) {
        if let Some(f) = FontChoice::parse(s) {
            a.ui_font = f;
        }
    }
    if let Some(s) = map.get(KEY_CODE_FONT).and_then(Value::as_str) {
        if let Some(f) = FontChoice::parse(s) {
            a.code_font = f;
        }
    }
    if let Some(v) = map.get(KEY_SCALE).and_then(Value::as_f64) {
        a.scale = snap_to_step(v as f32, &SCALE_STEPS, DEFAULT_SCALE);
    }
    if let Some(v) = map.get(KEY_TEXT_SIZE).and_then(Value::as_f64) {
        a.text_size = snap_to_step(v as f32, &TEXT_SIZE_STEPS, DEFAULT_TEXT_SIZE);
    }
    a.sanitized()
}

/// Write appearance settings into a `desktop.json` map, leaving every other key intact.
pub fn save_appearance_to_map(map: &mut serde_json::Map<String, Value>, a: &Appearance) {
    let a = a.clone().sanitized();
    map.insert(KEY_THEME.to_string(), Value::String(a.theme));
    map.insert(KEY_UI_FONT.to_string(), Value::String(a.ui_font.stored()));
    map.insert(
        KEY_CODE_FONT.to_string(),
        Value::String(a.code_font.stored()),
    );
    map.insert(KEY_SCALE.to_string(), serde_json::json!(a.scale));
    map.insert(KEY_TEXT_SIZE.to_string(), serde_json::json!(a.text_size));
}

/// Load appearance from a `desktop.json` path (missing/unreadable file -> defaults).
pub fn load_appearance_at(path: &Path) -> Appearance {
    let map = crate::read_desktop_map(path);
    load_appearance_from_map(&map)
}

/// Save appearance to a `desktop.json` path, preserving unknown keys and fields.
pub fn save_appearance_at(path: &Path, a: &Appearance) -> std::io::Result<()> {
    let mut map = crate::read_desktop_map(path);
    save_appearance_to_map(&mut map, a);
    crate::write_desktop_map(path, &map)
}

// ---------------------------------------------------------------- fonts

/// Bundled SIL OFL fonts (registered once per process). See `assets/fonts/OFL-*.txt`.
const JETBRAINS_MONO_BYTES: &[u8] = include_bytes!("../assets/fonts/JetBrainsMono.ttf");
const CASCADIA_MONO_BYTES: &[u8] = include_bytes!("../assets/fonts/CascadiaMono.ttf");
const OPENMONO_BYTES: &[u8] = include_bytes!("../assets/fonts/OpenMono-Regular.ttf");

pub const JETBRAINS_MONO_FAMILY: &str = "JetBrains Mono";
pub const CASCADIA_MONO_FAMILY: &str = "Cascadia Mono";
pub const OPENMONO_FAMILY: &str = "OpenMono";

/// Register bundled fonts into Rune's process-wide collection once. Safe to call before or after
/// the runtime exists; duplicate registrations are no-ops.
pub fn register_bundled_fonts() {
    static ONCE: OnceLock<()> = OnceLock::new();
    ONCE.get_or_init(|| {
        let _ = rune::text::add_static_font(JETBRAINS_MONO_BYTES);
        let _ = rune::text::add_static_font(CASCADIA_MONO_BYTES);
        let _ = rune::text::add_static_font(OPENMONO_BYTES);
    });
}

/// Whether a family is offered by one of the bundled font files.
pub fn bundled_family(name: &str) -> bool {
    [JETBRAINS_MONO_FAMILY, CASCADIA_MONO_FAMILY, OPENMONO_FAMILY]
        .iter()
        .any(|f| f.eq_ignore_ascii_case(name))
}

/// Whether Rune can resolve `name`: bundled or installed on this system.
pub fn family_available(name: &str) -> bool {
    if bundled_family(name) {
        return true;
    }
    rune::text::installed_families()
        .iter()
        .any(|f| f.name().eq_ignore_ascii_case(name))
}

/// All installed system families, sorted by Rune's registry (caller filters/searches).
pub fn installed_families() -> &'static [rune::text::InstalledFamily] {
    rune::text::installed_families()
}

fn css_family(name: &str) -> String {
    if !name.is_empty()
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
    {
        name.to_string()
    } else {
        format!("\"{}\"", name.replace('\\', "\\\\").replace('"', "\\\""))
    }
}

/// Resolve a font choice to a family name if usable; `None` means fall back to default.
fn choice_family(choice: &FontChoice) -> Option<&str> {
    match choice {
        FontChoice::Default => None,
        FontChoice::JetBrainsMono => Some(JETBRAINS_MONO_FAMILY),
        FontChoice::CascadiaMono => Some(CASCADIA_MONO_FAMILY),
        FontChoice::OpenCodeMono => Some(OPENMONO_FAMILY),
        FontChoice::Installed(name) => Some(name.as_str()),
    }
}

/// The `(sans, mono)` CSS family lists for Rune's `set_font_families` / `choose_families`.
/// Missing installed families fall back to the app defaults without error.
pub fn families_for(app: &Appearance) -> (String, String) {
    let sans = match choice_family(&app.ui_font) {
        Some(name) if family_available(name) => css_family(name),
        _ => "Inter".to_string(),
    };
    let mono = match choice_family(&app.code_font) {
        Some(name) if family_available(name) => css_family(name),
        _ => "ui-monospace".to_string(),
    };
    (sans, mono)
}

/// Apply fonts at launch, before the window's TextSystem is created. Must run after
/// `AppSpec::new` has installed Rune's hooks.
pub fn apply_startup(app: &Appearance) {
    register_bundled_fonts();
    let (sans, mono) = families_for(app);
    rune::text::choose_families(&sans, &mono);
}

/// Startup appearance: the saved `desktop.json` appearance in the live app, or the default
/// (with `--wot-*` scene overrides) in tests/headless runs. Never reads the user's real
/// `desktop.json` in tests or headless snapshots.
pub fn startup_appearance() -> &'static Appearance {
    static STARTUP: OnceLock<Appearance> = OnceLock::new();
    STARTUP.get_or_init(|| {
        let mut app = if cfg!(test)
            || rune::is_headless()
            || std::env::var_os("WOT_DESKTOP_NO_DAEMON").is_some()
        {
            Appearance::default()
        } else {
            load_appearance_at(&crate::desktop_config_path())
        };
        apply_cli_overrides(&mut app);
        app.sanitized()
    })
}

/// Parse app-specific extra args (`--wot-theme`, `--wot-font`, `--wot-code-font`,
/// `--wot-scale`, `--wot-text-size`) used with `--snap`/`--scene` for verification.
pub fn apply_cli_overrides(app: &mut Appearance) {
    let args = rune::extra_args();
    let mut i = 0;
    while i < args.len() {
        let key = args[i].as_str();
        let next = || args.get(i + 1).map(String::as_str);
        match key {
            "--wot-theme" => {
                if let Some(v) = next() {
                    app.theme = v.to_string();
                    i += 1;
                }
            }
            "--wot-font" => {
                if let Some(v) = next() {
                    if let Some(f) = FontChoice::parse(v) {
                        app.ui_font = f;
                    }
                    i += 1;
                }
            }
            "--wot-code-font" => {
                if let Some(v) = next() {
                    if let Some(f) = FontChoice::parse(v) {
                        app.code_font = f;
                    }
                    i += 1;
                }
            }
            "--wot-scale" => {
                if let Some(v) = next() {
                    if let Ok(n) = v.parse::<f32>() {
                        app.scale = n;
                    }
                    i += 1;
                }
            }
            "--wot-text-size" => {
                if let Some(v) = next() {
                    if let Ok(n) = v.parse::<f32>() {
                        app.text_size = n;
                    }
                    i += 1;
                }
            }
            _ => {}
        }
        i += 1;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::body;

    fn rgb(hex: &str) -> (f32, f32, f32) {
        let h = hex.trim_start_matches('#');
        let p = |i: usize| u8::from_str_radix(&h[i..i + 2], 16).unwrap_or(0) as f32 / 255.0;
        (p(0), p(2), p(4))
    }

    fn lum(hex: &str) -> f32 {
        let (r, g, b) = rgb(hex);
        let f = |c: f32| {
            if c <= 0.04045 {
                c / 12.92
            } else {
                ((c + 0.055) / 1.055).powf(2.4)
            }
        };
        0.2126 * f(r) + 0.7152 * f(g) + 0.0722 * f(b)
    }

    fn contrast(a: &str, b: &str) -> f32 {
        let (la, lb) = (lum(a), lum(b));
        (la.max(lb) + 0.05) / (la.min(lb) + 0.05)
    }

    #[test]
    fn palette_table_is_complete_and_default_matches_existing_tokens() {
        assert!(THEMES.len() >= 11, "default plus about ten themes");
        assert_eq!(THEMES[0].id, DEFAULT_THEME_ID);
        assert!(THEMES[0].dark);
        assert!(THEMES.iter().any(|t| !t.dark), "at least one light theme");
        assert!(THEMES.iter().filter(|t| !t.dark).count() >= 2);
        let mut ids = std::collections::HashSet::new();
        for t in &THEMES {
            assert!(ids.insert(t.id), "duplicate theme id {}", t.id);
            assert!(!t.name.is_empty());
            for role in Role::ALL {
                let v = t.palette.get(role);
                assert!(
                    color::hex(v).is_some(),
                    "{} role {:?} invalid colour {v:?}",
                    t.id,
                    role
                );
            }
        }
        // The default palette is today's look, field for field.
        let d = &THEMES[0].palette;
        let expected = [
            (Role::WindowBg, crate::WINDOW_BG),
            (Role::AppBg, crate::APP_BG),
            (Role::SidebarBg, crate::SIDEBAR_BG),
            (Role::ShellBg, crate::SHELL_BG),
            (Role::Surface, crate::SURFACE),
            (Role::Surface2, crate::SURFACE2),
            (Role::Selected, crate::BUBBLE_BOT),
            (Role::Border, crate::BORDER),
            (Role::Border2, crate::BORDER2),
            (Role::Border3, crate::BORDER3),
            (Role::Text, crate::TEXT),
            (Role::Text2, crate::TEXT2),
            (Role::Text3, crate::TEXT3),
            (Role::Muted, crate::MUTED),
            (Role::Amber, crate::AMBER),
            (Role::Red, crate::RED),
            (Role::Green, crate::GREEN_OK),
            (Role::SwitchOn, crate::SWITCH_ON_TRACK),
            (Role::SwitchOnHover, crate::SWITCH_ON_TRACK_HOVER),
            (Role::RaisedSoft, "#1a1a1a"),
            (Role::BubbleEdit, "#2c2c2c"),
            (Role::ModalBg, "#171717"),
            (Role::TableHead, "#181818"),
            (Role::TextBright, "#ffffff"),
            (Role::InverseBg, "#f5f5f5"),
            (Role::InverseFg, "#111111"),
        ];
        for (role, hex) in expected {
            assert_eq!(d.get(role), hex, "default {role:?}");
        }
        assert_eq!(Role::from_default_hex("#101010"), Some(Role::ShellBg));
        assert_eq!(Role::from_default_hex("#ffffff"), Some(Role::TextBright));
        assert_eq!(Role::from_default_hex("#not-a-colour"), None);
    }

    #[test]
    fn every_theme_meets_text_contrast_on_its_surfaces() {
        let main_surfaces = [
            "window_bg",
            "app_bg",
            "sidebar_bg",
            "shell_bg",
            "surface",
            "raised_soft",
            "surface2",
            "selected",
            "modal_bg",
            "table_head",
            "bubble_edit",
        ];
        let soft_surfaces = [
            "window_bg",
            "app_bg",
            "sidebar_bg",
            "shell_bg",
            "surface",
            "raised_soft",
            "surface2",
            "modal_bg",
            "table_head",
        ];
        let text_surfaces = ["app_bg", "shell_bg", "surface", "modal_bg", "table_head"];
        let muted_roles = ["text3", "muted", "meta_bright", "date_text"];
        let body_roles = ["text", "text_bright"];
        let soft_body = ["text2", "meta_body"];
        let semantic = [
            "amber", "red", "green", "info", "code_fg", "add_fg", "del_fg",
        ];
        for t in &THEMES {
            let p = &t.palette;
            let get = |f: &str| -> &'static str {
                match f {
                    "window_bg" => p.window_bg,
                    "app_bg" => p.app_bg,
                    "sidebar_bg" => p.sidebar_bg,
                    "shell_bg" => p.shell_bg,
                    "surface" => p.surface,
                    "raised_soft" => p.raised_soft,
                    "surface2" => p.surface2,
                    "selected" => p.selected,
                    "modal_bg" => p.modal_bg,
                    "table_head" => p.table_head,
                    "bubble_edit" => p.bubble_edit,
                    "warning_soft_bg" => p.warning_soft_bg,
                    "warning_tag_bg" => p.warning_tag_bg,
                    "diff_add_bg" => p.diff_add_bg,
                    "diff_del_bg" => p.diff_del_bg,
                    _ => unreachable!(),
                }
            };
            for role in body_roles {
                for s in main_surfaces {
                    let c = contrast(p.get_role(role), get(s));
                    assert!(c >= 4.5, "{}: {role} on {s} is {c:.2} (need 4.5)", t.id);
                }
            }
            for role in soft_body {
                for s in soft_surfaces {
                    let c = contrast(p.get_role(role), get(s));
                    assert!(c >= 4.5, "{}: {role} on {s} is {c:.2} (need 4.5)", t.id);
                }
                let c = contrast(p.get_role(role), p.warning_soft_bg);
                assert!(c >= 4.5, "{}: {role} on warning_soft_bg {c:.2}", t.id);
            }
            for role in muted_roles {
                for s in soft_surfaces {
                    let c = contrast(p.get_role(role), get(s));
                    assert!(c >= 3.0, "{}: {role} on {s} is {c:.2} (need 3.0)", t.id);
                }
            }
            for role in semantic {
                for s in text_surfaces {
                    let c = contrast(p.get_role(role), get(s));
                    assert!(c >= 4.5, "{}: {role} on {s} is {c:.2} (need 4.5)", t.id);
                }
            }
            for (role, bg) in [
                ("add_fg", "diff_add_bg"),
                ("del_fg", "diff_del_bg"),
                ("amber", "warning_soft_bg"),
                ("red", "warning_soft_bg"),
            ] {
                let c = contrast(p.get_role(role), get(bg));
                assert!(c >= 4.5, "{}: {role} on {bg} is {c:.2}", t.id);
            }
            let inv = contrast(p.inverse_fg, p.inverse_bg);
            assert!(inv >= 4.5, "{}: inverse pair {inv:.2}", t.id);
            let hover = contrast(p.inverse_fg, p.text_bright);
            assert!(hover >= 4.5, "{}: inverse hover pair {hover:.2}", t.id);
            let danger = contrast(p.on_danger, p.red);
            assert!(danger >= 4.5, "{}: on_danger vs red {danger:.2}", t.id);
            for track in [p.switch_on, p.switch_on_hover, p.switch_off_track] {
                let c = contrast(p.switch_thumb_top, track);
                assert!(c >= 4.5, "{}: switch thumb vs track {c:.2}", t.id);
            }
        }
    }

    impl Palette {
        fn get_role(&self, role: &str) -> &'static str {
            match role {
                "text" => self.text,
                "text_bright" => self.text_bright,
                "text2" => self.text2,
                "text3" => self.text3,
                "muted" => self.muted,
                "meta_bright" => self.meta_bright,
                "meta_body" => self.meta_body,
                "date_text" => self.date_text,
                "amber" => self.amber,
                "red" => self.red,
                "green" => self.green,
                "info" => self.info,
                "code_fg" => self.code_fg,
                "add_fg" => self.add_fg,
                "del_fg" => self.del_fg,
                "inverse_bg" => self.inverse_bg,
                "inverse_fg" => self.inverse_fg,
                _ => panic!("unknown role {role}"),
            }
        }
    }

    #[test]
    fn appearance_round_trips_and_preserves_unknown_desktop_keys() {
        let dir = std::env::temp_dir().join(format!("wot-appearance-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("desktop.json");
        std::fs::write(
            &path,
            r#"{"other":{"keep":true},"panel_collapsed":true,"appearance_style":"legacy"}"#,
        )
        .unwrap();
        let saved = Appearance {
            theme: "tokyonight".into(),
            ui_font: FontChoice::JetBrainsMono,
            code_font: FontChoice::Installed("Menlo".into()),
            scale: 1.25,
            text_size: 1.1,
        };
        save_appearance_at(&path, &saved).unwrap();
        let map = crate::read_desktop_map(&path);
        assert_eq!(map.get("other"), Some(&serde_json::json!({"keep": true})));
        assert_eq!(map.get("panel_collapsed"), Some(&serde_json::json!(true)));
        assert_eq!(
            map.get("appearance_style"),
            Some(&serde_json::json!("legacy"))
        );
        assert_eq!(load_appearance_at(&path), saved);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn invalid_appearance_values_fall_back_and_steps_are_limited() {
        let mut map = serde_json::Map::new();
        map.insert(
            "appearance_theme".into(),
            Value::String("no-such-theme".into()),
        );
        map.insert("appearance_ui_font".into(), Value::String("bogus".into()));
        map.insert(
            "appearance_code_font".into(),
            Value::String("family:".into()),
        );
        map.insert("appearance_scale".into(), Value::Number(3.into()));
        map.insert("appearance_text_size".into(), Value::String("big".into()));
        let a = load_appearance_from_map(&map);
        assert_eq!(a, Appearance::default());
        let mut map2 = serde_json::Map::new();
        map2.insert("appearance_scale".into(), serde_json::json!(1.13));
        map2.insert("appearance_text_size".into(), serde_json::json!(1.5));
        map2.insert("appearance_theme".into(), Value::String("nord".into()));
        let b = load_appearance_from_map(&map2);
        assert_eq!(b.theme, "nord");
        assert_eq!(b.scale, DEFAULT_SCALE);
        assert_eq!(b.text_size, DEFAULT_TEXT_SIZE);
        // Stored forms parse back, and malformed forms are rejected.
        for c in [
            FontChoice::Default,
            FontChoice::JetBrainsMono,
            FontChoice::CascadiaMono,
            FontChoice::OpenCodeMono,
            FontChoice::Installed("Avenir Next".into()),
        ] {
            assert_eq!(FontChoice::parse(&c.stored()), Some(c.clone()));
        }
        assert_eq!(FontChoice::parse("family:   "), None);
        assert_eq!(FontChoice::parse("nonsense"), None);
        // Limits at both ends and default reset.
        let mut s = Appearance::default();
        s.scale = *SCALE_STEPS.last().unwrap();
        assert_eq!(s.scale_step_up(), 1.5);
        s.scale = SCALE_STEPS[0];
        assert_eq!(s.scale_step_down(), 0.8);
        s.scale = 1.0;
        assert_eq!(s.scale_step_up(), 1.1);
        assert_eq!(s.scale_step_down(), 0.9);
        s.text_size = *TEXT_SIZE_STEPS.last().unwrap();
        assert_eq!(s.text_size_step_up(), 1.2);
        s.text_size = TEXT_SIZE_STEPS[0];
        assert_eq!(s.text_size_step_down(), 0.9);
        s.text_size = 1.0;
        assert_eq!(s.text_size_step_up(), 1.05);
        assert_eq!(s.text_size_step_down(), 0.95);
        assert_eq!(Appearance::default().scale, DEFAULT_SCALE);
        assert_eq!(Appearance::default().text_size, DEFAULT_TEXT_SIZE);
    }

    #[test]
    fn missing_fonts_fall_back_to_defaults_without_error() {
        let mut a = Appearance::default();
        assert_eq!(
            families_for(&a),
            ("Inter".to_string(), "ui-monospace".to_string())
        );
        a.ui_font = FontChoice::JetBrainsMono;
        a.code_font = FontChoice::OpenCodeMono;
        let (sans, mono) = families_for(&a);
        assert!(sans.contains(JETBRAINS_MONO_FAMILY), "sans={sans}");
        assert!(mono.contains(OPENMONO_FAMILY), "mono={mono}");
        assert!(family_available(JETBRAINS_MONO_FAMILY));
        assert!(family_available(CASCADIA_MONO_FAMILY));
        assert!(family_available(OPENMONO_FAMILY));
        a.ui_font = FontChoice::Installed("Definitely Not Installed Font 9f3a".into());
        a.code_font = FontChoice::Installed("Definitely Not Installed Font 9f3a".into());
        assert_eq!(
            families_for(&a),
            ("Inter".to_string(), "ui-monospace".to_string())
        );
        assert!(!family_available("Definitely Not Installed Font 9f3a"));
        // Light/dark themes request matching native chrome.
        let mut dark = Appearance::default();
        dark.theme = "dracula".into();
        assert_eq!(dark.color_scheme(), rune::ColorScheme::Dark);
        dark.theme = "catppuccin-latte".into();
        assert_eq!(dark.color_scheme(), rune::ColorScheme::Light);
    }

    #[test]
    fn theme_activation_and_fixed_colours() {
        let mut a = Appearance::default();
        activate(&a);
        let default_surface = c("#141414");
        let default_accent = fixed("#2a2a2a");
        a.theme = "tokyonight".into();
        a.text_size = 1.2;
        activate(&a);
        assert_eq!(active_theme(), theme_index("tokyonight"));
        assert_ne!(c("#141414"), default_surface, "palette changed");
        assert_eq!(
            fixed("#2a2a2a"),
            default_accent,
            "fixed colors never follow themes"
        );
        assert_eq!(c("#3ee6d2"), fixed("#3ee6d2"), "wot accents are fixed");
        let b = body(10.0, 400.0);
        assert!(
            (b.size - 12.0).abs() < 0.001,
            "body follows text size: {}",
            b.size
        );
        assert!((b.line_height - 18.0).abs() < 0.001);
        // Restore the default on this test thread.
        activate(&Appearance::default());
        assert_eq!(c("#141414"), default_surface);
    }
}

#[cfg(test)]
mod font_face_tests {
    use super::*;

    #[test]
    fn bundled_font_faces_match_family_constants() {
        for (bytes, family) in [
            (JETBRAINS_MONO_BYTES, JETBRAINS_MONO_FAMILY),
            (CASCADIA_MONO_BYTES, CASCADIA_MONO_FAMILY),
            (OPENMONO_BYTES, OPENMONO_FAMILY),
        ] {
            let names = rune::text::add_static_font(bytes);
            assert!(
                names.iter().any(|n| n.eq_ignore_ascii_case(family)),
                "bundled font family {family} not found in {names:?}"
            );
        }
    }
}
