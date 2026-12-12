//! File categories used for colouring.

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Category {
    Video,
    Audio,
    Image,
    Code,
    Archive,
    Binary,
    Document,
    Other,
}

impl Category {
    pub const ALL: [Category; 8] = [
        Category::Video,
        Category::Audio,
        Category::Image,
        Category::Code,
        Category::Archive,
        Category::Binary,
        Category::Document,
        Category::Other,
    ];

    pub fn from_name(name: &str) -> Self {
        let ext = match name.rsplit_once('.') {
            Some((stem, ext)) if !stem.is_empty() => ext.to_ascii_lowercase(),
            _ => return Category::Other,
        };
        match ext.as_str() {
            "mp4" | "mkv" | "mov" | "avi" | "wmv" | "webm" | "m4v" | "mpg" | "mpeg" | "flv"
            | "m2ts" => Category::Video,
            "mp3" | "wav" | "flac" | "aac" | "ogg" | "m4a" | "wma" | "opus" => Category::Audio,
            "jpg" | "jpeg" | "png" | "gif" | "bmp" | "tif" | "tiff" | "webp" | "heic" | "raw"
            | "cr2" | "cr3" | "nef" | "arw" | "dng" | "psd" | "svg" | "ico" => Category::Image,
            "rs" | "c" | "h" | "cpp" | "hpp" | "cs" | "java" | "py" | "js" | "ts" | "tsx"
            | "jsx" | "go" | "rb" | "php" | "swift" | "kt" | "json" | "toml" | "yaml" | "yml"
            | "xml" | "html" | "css" | "md" | "sql" | "sh" | "ps1" | "lock" => Category::Code,
            "zip" | "7z" | "rar" | "tar" | "gz" | "bz2" | "xz" | "zst" | "iso" | "cab" | "msi"
            | "img" | "vhd" | "vhdx" | "vmdk" | "wim" => Category::Archive,
            "exe" | "dll" | "sys" | "lib" | "a" | "o" | "obj" | "pdb" | "so" | "dylib" | "rlib"
            | "bin" | "dat" | "pak" | "node" | "rmeta" => Category::Binary,
            "pdf" | "doc" | "docx" | "xls" | "xlsx" | "ppt" | "pptx" | "txt" | "rtf" | "odt"
            | "csv" | "epub" => Category::Document,
            _ => Category::Other,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Category::Video => "Video",
            Category::Audio => "Audio",
            Category::Image => "Images",
            Category::Code => "Code",
            Category::Archive => "Archives",
            Category::Binary => "Binaries",
            Category::Document => "Documents",
            Category::Other => "Other",
        }
    }

    /// Fill colour (sRGB) and a matching dark text colour.
    pub fn colors(self) -> ([u8; 3], [u8; 3]) {
        match self {
            Category::Video => ([0x85, 0xB7, 0xEB], [0x04, 0x2C, 0x53]),
            Category::Audio => ([0x5D, 0xCA, 0xA5], [0x04, 0x34, 0x2C]),
            Category::Image => ([0x97, 0xC4, 0x59], [0x17, 0x34, 0x04]),
            Category::Code => ([0xAF, 0xA9, 0xEC], [0x26, 0x21, 0x5C]),
            Category::Archive => ([0xFA, 0xC7, 0x75], [0x41, 0x24, 0x02]),
            Category::Binary => ([0xF0, 0x99, 0x7B], [0x4A, 0x1B, 0x0C]),
            Category::Document => ([0xED, 0x93, 0xB1], [0x4B, 0x15, 0x28]),
            Category::Other => ([0xD3, 0xD1, 0xC7], [0x2C, 0x2C, 0x2A]),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn classifies_by_extension() {
        assert_eq!(Category::from_name("trip.MP4"), Category::Video);
        assert_eq!(Category::from_name("main.rs"), Category::Code);
        assert_eq!(Category::from_name("disk.vhdx"), Category::Archive);
        assert_eq!(Category::from_name(".gitignore"), Category::Other);
        assert_eq!(Category::from_name("README"), Category::Other);
    }
}
