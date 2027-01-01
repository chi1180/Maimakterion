use super::*;

impl SearchIndex {

    pub fn remove_conversation(&mut self, conversation_id: &str) -> rusqlite::Result<()> {
        let transaction = self.conn.transaction()?;
        let ids: Vec<i64> = {
            let mut statement =
                transaction.prepare("SELECT id FROM chunks WHERE conversation_id = ?1")?;
            let rows = statement.query_map([conversation_id], |row| row.get(0))?;
            rows.collect::<rusqlite::Result<_>>()?
        };
        for id in ids {
            transaction.execute("DELETE FROM chunk_vectors WHERE chunk_id = ?1", [id])?;
            transaction.execute("DELETE FROM chunks_fts WHERE rowid = ?1", [id])?;
        }
        transaction.execute(
            "DELETE FROM chunks WHERE conversation_id = ?1",
            [conversation_id],
        )?;
        transaction.execute(
            "DELETE FROM message_index WHERE conversation_id = ?1",
            [conversation_id],
        )?;
        transaction.execute(
            "DELETE FROM conversations_indexed WHERE conversation_id = ?1",
            [conversation_id],
        )?;
        transaction.commit()
    }

    /// Empties the whole index, used by the manual rebuild.
    pub fn clear(&mut self) -> rusqlite::Result<()> {
        self.conn.execute_batch(
            "DELETE FROM chunk_vectors;
             DELETE FROM chunks;
             DELETE FROM chunks_fts;
             DELETE FROM message_index;
             DELETE FROM conversations_indexed;",
        )
    }

    /// Hybrid search: nearest neighbours by vector plus keyword matches, fused
    /// with reciprocal rank fusion. Every hit also carries the cosine
    /// similarity of its chunk to the query, as a 0–100 score.
    pub fn search(
        &self,
        query_text: &str,
        query_embedding: &[f32],
        limit: usize,
    ) -> rusqlite::Result<Vec<Hit>> {
        let candidates = CANDIDATES.max(limit);
        let vector = self.search_vectors(query_embedding, candidates)?;
        let keyword = self
            .search_keywords(query_text, candidates)
            .unwrap_or_default();

        // Cosine similarity is read from the stored vector for every candidate,
        // including ones found only by keyword, so the score means the same
        // thing for all of them.
        let mut similarity: HashMap<i64, f32> = HashMap::new();
        for hit in vector.iter().chain(keyword.iter()) {
            similarity
                .entry(hit.id)
                .or_insert_with(|| self.cosine_to(hit.id, query_embedding).unwrap_or(0.0));
        }
        Ok(fuse(vector, keyword, &similarity, limit, query_text))
    }

    /// Cosine similarity between the query and one stored chunk vector.
    pub(crate) fn cosine_to(&self, chunk_id: i64, query_embedding: &[f32]) -> rusqlite::Result<f32> {
        let blob: Vec<u8> = self.conn.query_row(
            "SELECT embedding FROM chunk_vectors WHERE chunk_id = ?1",
            [chunk_id],
            |row| row.get(0),
        )?;
        Ok(cosine_similarity(query_embedding, &blob_to_vec(&blob)))
    }

    pub(crate) fn search_vectors(
        &self,
        query_embedding: &[f32],
        limit: usize,
    ) -> rusqlite::Result<Vec<RawHit>> {
        let mut statement = self.conn.prepare(
            "WITH knn AS (
                 SELECT chunk_id, distance
                 FROM chunk_vectors
                 WHERE embedding MATCH ?1 AND k = ?2
             )
             SELECT c.id, c.conversation_id, c.message_index, c.role, c.text
             FROM knn JOIN chunks c ON c.id = knn.chunk_id
             ORDER BY knn.distance",
        )?;
        let rows = statement.query_map(
            params![vec_to_blob(query_embedding), limit as i64],
            row_to_hit,
        )?;
        rows.collect()
    }

    pub(crate) fn search_keywords(&self, query_text: &str, limit: usize) -> rusqlite::Result<Vec<RawHit>> {
        let Some(fts) = fts_query(query_text) else {
            return Ok(Vec::new());
        };
        let mut statement = self.conn.prepare(
            "SELECT c.id, c.conversation_id, c.message_index, c.role, c.text
             FROM chunks_fts JOIN chunks c ON c.id = chunks_fts.rowid
             WHERE chunks_fts MATCH ?1
             ORDER BY bm25(chunks_fts)
             LIMIT ?2",
        )?;
        let rows = statement.query_map(params![fts, limit as i64], row_to_hit)?;
        rows.collect()
    }
}
