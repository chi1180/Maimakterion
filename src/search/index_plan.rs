use super::*;

impl SearchIndex {
    /// Works out which messages need embedding and which chunks must go,
    /// without touching Ollama. Only messages whose text changed are re-embedded.

    pub fn plan(&self, conversation: &Conversation) -> rusqlite::Result<IndexPlan> {
        let existing: HashMap<usize, i64> = {
            let mut statement = self.conn.prepare(
                "SELECT message_index, content_hash FROM message_index WHERE conversation_id = ?1",
            )?;
            let rows = statement.query_map([&conversation.id], |row| {
                Ok((row.get::<_, i64>(0)? as usize, row.get::<_, i64>(1)?))
            })?;
            rows.collect::<rusqlite::Result<_>>()?
        };

        let mut pending = Vec::new();
        let mut removed = Vec::new();
        for (index, message) in conversation.messages.iter().enumerate() {
            let text = indexable_text(message);
            // Unchanged messages are skipped before any chunking work.
            let hash = content_hash(&text);
            if existing.get(&index) == Some(&hash) {
                continue;
            }
            let chunks = chunk_text(&text);
            if chunks.is_empty() {
                if existing.contains_key(&index) {
                    removed.push(index);
                }
                continue;
            }
            pending.push(PendingMessage {
                index,
                role: message.role.clone(),
                hash,
                chunks,
            });
        }
        // Messages that no longer exist (edit prompt truncates the log).
        for index in existing.keys() {
            if *index >= conversation.messages.len() {
                removed.push(*index);
            }
        }
        removed.sort_unstable();
        removed.dedup();

        Ok(IndexPlan { pending, removed })
    }

    /// Writes a planned pass. `embeddings` holds one vector per chunk, in the
    /// order the chunks appear across `plan.pending`.
    pub fn apply(
        &mut self,
        conversation_id: &str,
        updated_at: u64,
        plan: &IndexPlan,
        embeddings: &[Vec<f32>],
    ) -> rusqlite::Result<()> {
        let transaction = self.conn.transaction()?;

        for index in &plan.removed {
            delete_message_chunks(&transaction, conversation_id, *index)?;
            transaction.execute(
                "DELETE FROM message_index WHERE conversation_id = ?1 AND message_index = ?2",
                params![conversation_id, *index as i64],
            )?;
        }

        let mut cursor = 0usize;
        for message in &plan.pending {
            delete_message_chunks(&transaction, conversation_id, message.index)?;
            for (chunk_index, chunk) in message.chunks.iter().enumerate() {
                let embedding = embeddings
                    .get(cursor)
                    .ok_or(rusqlite::Error::InvalidQuery)?;
                cursor += 1;
                transaction.execute(
                    "INSERT INTO chunks(conversation_id, message_index, role, chunk_index, text)
                     VALUES(?1, ?2, ?3, ?4, ?5)",
                    params![
                        conversation_id,
                        message.index as i64,
                        message.role,
                        chunk_index as i64,
                        chunk
                    ],
                )?;
                let id = transaction.last_insert_rowid();
                transaction.execute(
                    "INSERT INTO chunk_vectors(chunk_id, embedding) VALUES(?1, ?2)",
                    params![id, vec_to_blob(embedding)],
                )?;
                transaction.execute(
                    "INSERT INTO chunks_fts(rowid, text) VALUES(?1, ?2)",
                    params![id, chunk],
                )?;
            }
            transaction.execute(
                "INSERT INTO message_index(conversation_id, message_index, content_hash)
                 VALUES(?1, ?2, ?3)
                 ON CONFLICT(conversation_id, message_index)
                 DO UPDATE SET content_hash = excluded.content_hash",
                params![conversation_id, message.index as i64, message.hash],
            )?;
        }

        transaction.execute(
            "INSERT INTO conversations_indexed(conversation_id, updated_at) VALUES(?1, ?2)
             ON CONFLICT(conversation_id) DO UPDATE SET updated_at = excluded.updated_at",
            params![conversation_id, updated_at as i64],
        )?;
        transaction.commit()
    }

}
