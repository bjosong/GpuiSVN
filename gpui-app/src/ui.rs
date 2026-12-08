use gpui_kit::component::v_flex;
use gpui_kit::component::{Icon, IconName, Sizable as _};
use gpui_kit::*;

/// Mirrors `src/design-tokens.css` so the GPUI shell matches the shipped UI.
#[derive(Clone, Copy)]
pub struct Palette {
    pub dark: bool,
    pub surface: Rgba,
    pub surface_low: Rgba,
    pub surface_lowest: Rgba,
    pub surface_container: Rgba,
    pub surface_container_high: Rgba,
    pub on_surface: Rgba,
    pub on_surface_variant: Rgba,
    pub muted: Rgba,
    pub outline: Rgba,
    pub outline_variant: Rgba,
    pub primary: Rgba,
    pub primary_fg: Rgba,
    pub primary_container: Rgba,
    pub on_primary_container: Rgba,
    pub success: Rgba,
    pub warning: Rgba,
    pub error: Rgba,
    pub toolbar: Rgba,
    pub sidebar: Rgba,
    pub status_modified_bg: Rgba,
    pub status_modified_fg: Rgba,
    pub status_added_bg: Rgba,
    pub status_added_fg: Rgba,
    pub status_error_bg: Rgba,
    pub status_error_fg: Rgba,
    pub status_unversioned_bg: Rgba,
    pub status_unversioned_fg: Rgba,
    pub diff_add_bg: Rgba,
    pub diff_del_bg: Rgba,
    pub diff_hunk: Rgba,
}

pub fn palette(dark: bool) -> Palette {
    if dark {
        Palette {
            dark: true,
            surface: rgb(0x101820),
            surface_low: rgb(0x131d26),
            surface_lowest: rgb(0x16212b),
            surface_container: rgb(0x1b2732),
            surface_container_high: rgb(0x263644),
            on_surface: rgb(0xe7eef6),
            on_surface_variant: rgb(0xaab9c8),
            muted: rgb(0x8494a3),
            outline: rgb(0x8494a3),
            outline_variant: rgb(0x344454),
            primary: rgb(0x8bc7fa),
            primary_fg: rgb(0x082840),
            primary_container: rgb(0x163c61),
            on_primary_container: rgb(0xd9edff),
            success: rgb(0x7fe3a2),
            warning: rgb(0xffd278),
            error: rgb(0xffb4ab),
            toolbar: rgb(0x16212b),
            sidebar: rgb(0x16212b),
            status_modified_bg: rgb(0x4a330a),
            status_modified_fg: rgb(0xffd278),
            status_added_bg: rgb(0x123d2a),
            status_added_fg: rgb(0x7fe3a2),
            status_error_bg: rgb(0x4d2028),
            status_error_fg: rgb(0xff9da7),
            status_unversioned_bg: rgb(0x2b2e59),
            status_unversioned_fg: rgb(0xb7bcff),
            diff_add_bg: rgb(0x14351f),
            diff_del_bg: rgb(0x3d1c20),
            diff_hunk: rgb(0x1f3a52),
        }
    } else {
        Palette {
            dark: false,
            surface: rgb(0xeceef1),
            surface_low: rgb(0xf6f6f7),
            surface_lowest: rgb(0xfcfcfd),
            surface_container: rgb(0xf0f1f3),
            surface_container_high: rgb(0xe7e9ed),
            on_surface: rgb(0x30343b),
            on_surface_variant: rgb(0x68717d),
            muted: rgb(0x798187),
            outline: rgb(0x9299a3),
            outline_variant: rgb(0xe0e2e6),
            primary: rgb(0x426b95),
            primary_fg: rgb(0xffffff),
            primary_container: rgb(0xe8eef5),
            on_primary_container: rgb(0x345574),
            success: rgb(0x15803d),
            warning: rgb(0xa16207),
            error: rgb(0xba1a1a),
            toolbar: rgb(0xfcfcfd),
            sidebar: rgb(0xfcfcfd),
            status_modified_bg: rgb(0xf8efcf),
            status_modified_fg: rgb(0x795b20),
            status_added_bg: rgb(0xeaf3ec),
            status_added_fg: rgb(0x1c6b3c),
            status_error_bg: rgb(0xfbe9eb),
            status_error_fg: rgb(0xa01b25),
            status_unversioned_bg: rgb(0xeceafc),
            status_unversioned_fg: rgb(0x4a4a9c),
            diff_add_bg: rgb(0xe6f4ea),
            diff_del_bg: rgb(0xfbe9eb),
            diff_hunk: rgb(0xe8eef5),
        }
    }
}

pub fn badge(text: impl Into<SharedString>, bg: Rgba, fg: Rgba) -> AnyElement {
    div()
        .flex()
        .items_center()
        .justify_center()
        .h(px(20.))
        .min_w(px(24.))
        .px_1()
        .rounded(px(4.))
        .bg(bg)
        .text_color(fg)
        .text_xs()
        .font_weight(FontWeight::SEMIBOLD)
        .child(text.into())
        .into_any_element()
}

pub fn empty_panel(
    icon: IconName,
    title: impl Into<SharedString>,
    description: impl Into<SharedString>,
    p: &Palette,
) -> AnyElement {
    v_flex()
        .size_full()
        .items_center()
        .justify_center()
        .gap_3()
        .child(
            div()
                .size(px(56.))
                .flex()
                .items_center()
                .justify_center()
                .rounded(px(16.))
                .bg(p.surface_container)
                .child(Icon::new(icon).with_size(px(26.)).text_color(p.muted)),
        )
        .child(
            div()
                .text_base()
                .font_weight(FontWeight::MEDIUM)
                .child(title.into()),
        )
        .child(
            div()
                .max_w(px(420.))
                .text_sm()
                .text_color(p.on_surface_variant)
                .child(description.into()),
        )
        .into_any_element()
}

/// 按扩展名选择文件类型图标（对应旧版 FileTypeIcon 的离线替代：组件默认图标集
/// 之外的 file-* 变体来自 gpui-kit-assets 全目录，字节由 AppAssets 提供）。
pub fn file_type_icon(path: &str, directory: bool) -> gpui_kit::assets::IconName {
    use gpui_kit::assets::IconName;
    if directory {
        return IconName::Folder;
    }
    let name = path
        .replace('\\', "/")
        .split('/')
        .next_back()
        .unwrap_or("")
        .to_ascii_lowercase();
    let extension = match name.rfind('.') {
        Some(dot) => &name[dot + 1..],
        None => "",
    };
    match extension {
        "rs" | "go" | "py" | "js" | "ts" | "jsx" | "tsx" | "mjs" | "cjs" | "java" | "kt"
        | "kts" | "swift" | "c" | "h" | "cpp" | "cc" | "cxx" | "hpp" | "cs" | "rb" | "php"
        | "pl" | "pm" | "lua" | "r" | "scala" | "dart" | "vue" | "svelte" | "astro" | "sh"
        | "bash" | "zsh" | "fish" | "ps1" | "bat" | "cmd" | "sql" | "xml" | "xsl" | "html"
        | "css" | "scss" | "less" => IconName::FileCode,
        "json" | "jsonc" | "yaml" | "yml" | "toml" | "ini" | "conf" | "cfg" | "properties"
        | "env" => IconName::FileBraces,
        "png" | "jpg" | "jpeg" | "gif" | "webp" | "bmp" | "ico" | "svg" | "tif" | "tiff"
        | "heic" | "psd" | "avif" => IconName::FileImage,
        "mp4" | "mov" | "avi" | "mkv" | "webm" | "flv" | "wmv" => IconName::FileVideoCamera,
        "mp3" | "wav" | "flac" | "aac" | "ogg" | "m4a" | "mid" | "midi" => IconName::FileMusic,
        "zip" | "tar" | "gz" | "bz2" | "xz" | "7z" | "rar" | "jar" | "war" => IconName::FileArchive,
        "csv" | "tsv" | "xls" | "xlsx" | "ods" => IconName::FileSpreadsheet,
        "ttf" | "otf" | "woff" | "woff2" | "eot" => IconName::FileType,
        "exe" | "dll" | "dylib" | "so" | "bin" | "class" | "o" | "a" | "lib" => IconName::FileCog,
        "txt" | "md" | "markdown" | "rst" | "adoc" | "log" | "doc" | "docx" | "pdf" | "rtf"
        | "epub" | "odt" => IconName::FileText,
        _ => IconName::File,
    }
}

#[cfg(test)]
mod tests {
    use crate::ui::file_type_icon;
    use gpui_kit::assets::IconName;

    #[test]
    fn maps_file_extensions_to_type_icons() {
        assert_eq!(file_type_icon("src/main.rs", false), IconName::FileCode);
        assert_eq!(file_type_icon("docs/readme.md", false), IconName::FileText);
        assert_eq!(
            file_type_icon("assets/logo.png", false),
            IconName::FileImage
        );
        assert_eq!(file_type_icon("x.JSON", false), IconName::FileBraces);
        assert_eq!(file_type_icon("a/b.zip", false), IconName::FileArchive);
        assert_eq!(file_type_icon("data.csv", false), IconName::FileSpreadsheet);
        assert_eq!(file_type_icon("fonts/f.ttf", false), IconName::FileType);
        assert_eq!(file_type_icon("bin/tool.exe", false), IconName::FileCog);
        assert_eq!(file_type_icon("clip.mp4", false), IconName::FileVideoCamera);
        assert_eq!(file_type_icon("song.mp3", false), IconName::FileMusic);
        assert_eq!(file_type_icon("LICENSE", false), IconName::File);
        assert_eq!(file_type_icon("src/deep", true), IconName::Folder);
    }
}
