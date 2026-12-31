//! How to do the things a user asks for most: from a job link to an
//! application, catching up from the inbox, preparing an interview.
//!
//! One text each (plugin/skills), told two ways: as a prompt the user picks,
//! and as a skill the model reads when it needs it.

use std::sync::LazyLock;

use cvstudio_core::place;
use include_dir::{include_dir, Dir};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};

static FOLDERS: Dir = include_dir!("$CARGO_MANIFEST_DIR/../../../plugin/skills");

pub struct Skill {
    pub name: String,
    pub description: String,
    /// The whole file, and the part of it below its header.
    pub text: &'static str,
    pub body: &'static str,
}

fn read(text: &'static str) -> Option<Skill> {
    let (head, body) = text.strip_prefix("---\n")?.split_once("\n---\n")?;
    let field = |k: &str| {
        let line = head.lines().find_map(|l| l.strip_prefix(k))?;
        Some(line.strip_prefix(':')?.trim().to_string())
    };
    Some(Skill {
        name: field("name")?,
        description: field("description")?,
        text,
        body: body.trim(),
    })
}

pub static ALL: LazyLock<Vec<Skill>> = LazyLock::new(|| {
    let files = FOLDERS.dirs().filter_map(|d| {
        let file = d.get_file(d.path().join("SKILL.md"))?;
        read(file.contents_utf8()?)
    });
    let mut all: Vec<Skill> = files.collect();
    all.sort_by(|a, b| a.name.cmp(&b.name));
    all
});

impl Skill {
    pub fn uri(&self) -> String {
        format!("skill://{}/SKILL.md", self.name)
    }

    pub fn entry(&self) -> Value {
        let digest = place::hex(&Sha256::digest(self.text.as_bytes()));
        json!({
            "uri": self.uri(),
            "frontmatter": {"name": self.name, "description": self.description},
            "resources": [{"uri": self.uri(), "digest": format!("sha256:{digest}"),
                           "size": self.text.len()}],
        })
    }

    fn title(&self) -> &str {
        match self.name.as_str() {
            "cv-studio-show" => "Show my CV",
            "cv-studio-apply" => "Apply to a job",
            "cv-studio-inbox" => "Catch up from my inbox",
            "cv-studio-interview-prep" => "Prepare an interview",
            name => name,
        }
    }

    pub fn prompt(&self) -> Value {
        json!({
            "name": self.name, "title": self.title(), "description": self.description,
            "arguments": [{
                "name": "request", "required": false,
                "description": "What you want, in your words: a job link, a company, an \
                                interview (optional)",
            }],
        })
    }

    /// The prompt as the model gets it, with what the user asked for.
    pub fn ask(&self, request: &str) -> Value {
        let text = match request.trim() {
            "" => self.body.to_string(),
            ask => format!("{}\n\n---\n\nWhat the user asked: {ask}", self.body),
        };
        json!({
            "description": self.description,
            "messages": [{"role": "user", "content": {"type": "text", "text": text}}],
        })
    }
}

/// By its name, or by the address of its file.
pub fn find(name: &str) -> Option<&'static Skill> {
    ALL.iter().find(|s| s.name == name || s.uri() == name)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_folder_is_a_skill() {
        assert_eq!(ALL.len(), FOLDERS.dirs().count());
        for s in ALL.iter() {
            assert_ne!(s.title(), s.name, "it has no title");
            assert!(!s.description.is_empty() && !s.body.is_empty());
            let plain = |c: char| c.is_ascii_lowercase() || c == '-';
            assert!(s.name.chars().all(plain) && s.name.len() <= 64);
            assert!(find(&s.uri()).is_some());
        }
    }
}
