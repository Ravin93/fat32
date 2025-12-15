use alloc::vec::Vec;
use alloc::string::String;
use alloc::string::ToString;

#[derive(Debug, Clone)]
pub struct Path {
    pub is_absolute: bool,
    pub components: Vec<String>,
}

/// Analyse une chaîne de chemin en structure Path.
pub fn parse_path(raw: &str) -> Path {
    let is_absolute = raw.starts_with('/');
    let components = raw
        .split('/')
        .filter(|part| !part.is_empty())
        .map(|s| s.to_string())
        .collect();

    Path {
        is_absolute,
        components,
    }
}

/// Normalise un Path : enlève les "." et applique les ".."
pub fn normalize_path(path: Path) -> Path {
    let mut stack = Vec::new();

    for part in path.components {
        match part.as_str() {
            "." => {}
            ".." => {
                stack.pop();
            }
            _ => {
                stack.push(part);
            }
        }
    }

    Path {
        is_absolute: path.is_absolute,
        components: stack,
    }
}

/// Renvoie le chemin parent (sans le dernier composant), ou None si pas de parent.
pub fn parent(path: &Path) -> Option<Path> {
    if path.components.is_empty() {
        return None;
    }

    let mut components = path.components.clone();
    components.pop();

    Some(Path {
        is_absolute: path.is_absolute,
        components,
    })
}

/// Renvoie le dernier composant du chemin (fichier ou répertoire), s'il existe.
pub fn file_name(path: &Path) -> Option<&str> {
    path.components.last().map(|s| s.as_str())
}