//! Conversation families reconstructed from transcript headers.

use std::collections::HashMap;
use std::collections::HashSet;
use std::io;

use super::SESSIONS_DIR;
use super::SessionMetaEntry;
use super::TranscriptEntry;
use super::TranscriptLoader;
use super::turns;

/// One saved conversation in a depth-first listing, with the turn it shares
/// with its parent. Older transcripts can lack a recorded split point.
#[derive(Debug)]
pub struct LineageEntry {
    pub project_id: String,
    pub session_id: String,
    pub depth: usize,
    pub fork_turn: Option<usize>,
    pub title: String,
}

impl TranscriptLoader {
    /// Read only headers to discover the family, then preview its members.
    /// Worktrees can store descendants under a different project.
    pub async fn lineage(&self, current: &str) -> io::Result<Vec<LineageEntry>> {
        let base = self.transcripts_base();
        if !base.try_exists()? {
            return Ok(Vec::new());
        }
        let mut projects = tokio::fs::read_dir(base).await?;
        let mut sessions = HashMap::new();
        let mut children = HashMap::<String, Vec<String>>::new();
        while let Some(project) = projects.next_entry().await? {
            let path = project.path().join(SESSIONS_DIR);
            if !path.is_dir() {
                continue;
            }
            let Some(project_id) = project.file_name().to_str().map(str::to_owned) else {
                continue;
            };
            let mut files = tokio::fs::read_dir(path).await?;
            while let Some(file) = files.next_entry().await? {
                let path = file.path();
                if path.extension().is_none_or(|ext| ext != "jsonl") {
                    continue;
                }
                let Some(id) = path.file_stem().and_then(|stem| stem.to_str()) else {
                    continue;
                };
                let Ok(mut meta) = self.load_session_meta(&project_id, id).await else {
                    continue;
                };
                if meta.session_id != id {
                    continue;
                }
                meta.project_id.clone_from(&project_id);
                if let Some(parent) = &meta.forked_from {
                    children
                        .entry(parent.clone())
                        .or_default()
                        .push(id.to_owned());
                }
                sessions.insert(id.to_owned(), meta);
            }
        }

        // Stop at a missing ancestor or cycle. Never synthesize a parent.
        let Some(mut root) = sessions.get(current) else {
            return Ok(Vec::new());
        };
        let mut visited = HashSet::new();
        while visited.insert(&root.session_id)
            && let Some(parent) = root.forked_from.as_ref().and_then(|id| sessions.get(id))
        {
            root = parent;
        }
        let mut stack = vec![(root.session_id.clone(), 0)];
        let mut family = Vec::new();
        while let Some((session_id, depth)) = stack.pop() {
            let Some(meta) = sessions.remove(&session_id) else {
                continue;
            };
            if let Some(mut descendants) = children.remove(&session_id) {
                descendants.retain(|id| sessions.contains_key(id));
                descendants.sort_by(|a, b| {
                    sessions[a]
                        .started_at
                        .cmp(&sessions[b].started_at)
                        .then(a.cmp(b))
                });
                stack.extend(
                    descendants
                        .into_iter()
                        .rev()
                        .map(|child| (child, depth + 1)),
                );
            }
            let title = self.branch_title(&meta).await.unwrap_or(meta.started_at);
            family.push(LineageEntry {
                project_id: meta.project_id,
                session_id,
                depth,
                fork_turn: meta.fork_turn,
                title,
            });
        }
        Ok(family)
    }

    /// Siblings share their first prompt. Show the first question after the
    /// split, falling back to the start time for a new or very large fork.
    async fn branch_title(&self, meta: &SessionMetaEntry) -> Option<String> {
        let Some(turn) = meta.fork_turn.filter(|turn| *turn > 0) else {
            return self
                .load_first_user_preview(&meta.project_id, &meta.session_id)
                .await
                .ok()
                .flatten();
        };
        let path = self.session_path(&meta.project_id, &meta.session_id);
        if tokio::fs::metadata(&path).await.ok()?.len() > 1024 * 1024 {
            return None;
        }
        let transcript = super::load_transcript_from_path(&path).await.ok()?;
        let turns = turns::boundaries(transcript.entries.iter().map(|line| &line.entry));
        if let Some((_, prompt)) = turns.get(turn) {
            return Some(prompt.clone());
        }
        let (end, _) = turns.get(turn - 1)?;
        transcript.entries[*end..].iter().find_map(|line| {
            if let TranscriptEntry::User(user) = &line.entry {
                Some(user.content.clone())
            } else {
                None
            }
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::transcript::AssistantEntry;
    use crate::transcript::TranscriptRecorder;
    use crate::transcript::UserEntry;
    use pretty_assertions::assert_eq;
    use std::path::Path;

    async fn fork(home: &Path, parent: &str, prompt: &str) -> String {
        let child = TranscriptRecorder::new_forked(
            home,
            home,
            None,
            "test",
            "agent".into(),
            parent.into(),
            vec![
                TranscriptEntry::User(UserEntry {
                    id: "common".into(),
                    content: "inherited question".into(),
                    attachments: vec![],
                }),
                TranscriptEntry::Assistant(AssistantEntry {
                    id: "reply".into(),
                    content: vec![],
                    agent: None,
                }),
            ],
        )
        .await
        .unwrap();
        child
            .record_user_message("id", prompt, vec![])
            .await
            .unwrap();
        child.flush().await.unwrap();
        child.shutdown().await.unwrap();
        child.session_id().to_owned()
    }

    #[tokio::test]
    async fn opening_a_grandchild_finds_its_sibling_branch_but_no_unrelated_chats() {
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path();
        let root = TranscriptRecorder::new(home, home, None, "test", None)
            .await
            .unwrap();
        root.flush().await.unwrap();
        root.shutdown().await.unwrap();
        let first = fork(home, root.session_id(), "first").await;
        let leaf = fork(home, &first, "leaf").await;
        let sibling = fork(home, root.session_id(), "sibling").await;
        fork(home, "missing", "unrelated").await;

        let family = TranscriptLoader::new(home.to_owned())
            .lineage(&leaf)
            .await
            .unwrap();
        assert_eq!(family.len(), 4);
        assert_eq!(family[0].session_id, root.session_id());
        let child = family.iter().position(|e| e.session_id == first).unwrap();
        assert_eq!(family[child].depth, 1);
        assert_eq!(family[child + 1].session_id, leaf);
        assert_eq!(family[child + 1].depth, 2);
        let sibling = family.iter().find(|e| e.session_id == sibling).unwrap();
        assert_eq!(sibling.title, "sibling");
        assert_eq!(sibling.fork_turn, Some(1));
    }
}
