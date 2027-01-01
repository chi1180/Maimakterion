use super::*;

pub(crate) fn row_to_hit(row: &rusqlite::Row<'_>) -> rusqlite::Result<RawHit> {
    Ok(RawHit {
        id: row.get(0)?,
        conversation_id: row.get(1)?,
        message_index: row.get::<_, i64>(2)? as usize,
        role: row.get(3)?,
        text: row.get(4)?,
    })
}

pub(crate) fn delete_message_chunks(
    conn: &Connection,
    conversation_id: &str,
    message_index: usize,
) -> rusqlite::Result<()> {
    let ids: Vec<i64> = {
        let mut statement = conn
            .prepare("SELECT id FROM chunks WHERE conversation_id = ?1 AND message_index = ?2")?;
        let rows = statement.query_map(params![conversation_id, message_index as i64], |row| {
            row.get(0)
        })?;
        rows.collect::<rusqlite::Result<_>>()?
    };
    for id in ids {
        conn.execute("DELETE FROM chunk_vectors WHERE chunk_id = ?1", [id])?;
        conn.execute("DELETE FROM chunks_fts WHERE rowid = ?1", [id])?;
    }
    conn.execute(
        "DELETE FROM chunks WHERE conversation_id = ?1 AND message_index = ?2",
        params![conversation_id, message_index as i64],
    )?;
    Ok(())
}

/// Merge the vector and keyword rankings. Each list contributes `1 / (k + rank)`
/// per hit, so a chunk found by both rises above one found by either alone.
/// `similarity` supplies the cosine score shown for every hit.
pub(crate) fn fuse(
    vector: Vec<RawHit>,
    keyword: Vec<RawHit>,
    similarity: &HashMap<i64, f32>,
    limit: usize,
    query: &str,
) -> Vec<Hit> {
    let mut scores: HashMap<i64, (f32, RawHit)> = HashMap::new();
    for (rank, hit) in vector.into_iter().enumerate() {
        let entry = scores.entry(hit.id).or_insert((0.0, hit));
        entry.0 += 1.0 / (RRF_K + rank as f32 + 1.0);
    }
    for (rank, hit) in keyword.into_iter().enumerate() {
        let entry = scores.entry(hit.id).or_insert((0.0, hit));
        entry.0 += 1.0 / (RRF_K + rank as f32 + 1.0);
    }

    let mut hits: Vec<(f32, RawHit)> = scores.into_values().collect();
    hits.sort_by(|a, b| b.0.partial_cmp(&a.0).unwrap_or(std::cmp::Ordering::Equal));
    hits.into_iter()
        .take(limit)
        .map(|(_rank, raw)| Hit {
            score: relevance_percent(similarity.get(&raw.id).copied().unwrap_or(0.0)),
            conversation_id: raw.conversation_id,
            message_index: raw.message_index,
            role: raw.role,
            snippet: make_snippet(&raw.text, query),
        })
        .collect()
}

/// Turn a cosine similarity into the 0–100 score shown in the results list.
///
/// `nomic-embed-text` scores even unrelated text around 0.5, so the raw value
/// is shown as-is: a high score means a close match, and the useful signal is
/// the spread within one result set.
pub(crate) fn relevance_percent(similarity: f32) -> f32 {
    (similarity * 100.0).clamp(0.0, 100.0)
}

/// Cosine similarity of two vectors; zero when either has no length.
pub(crate) fn cosine_similarity(a: &[f32], b: &[f32]) -> f32 {
    let mut dot = 0.0f32;
    let mut norm_a = 0.0f32;
    let mut norm_b = 0.0f32;
    for (x, y) in a.iter().zip(b) {
        dot += x * y;
        norm_a += x * x;
        norm_b += y * y;
    }
    if norm_a == 0.0 || norm_b == 0.0 {
        return 0.0;
    }
    dot / (norm_a.sqrt() * norm_b.sqrt())
}

/// Inverse of `vec_to_blob`.
pub(crate) fn blob_to_vec(blob: &[u8]) -> Vec<f32> {
    blob.as_chunks::<4>()
        .0
        .iter()
        .map(|bytes| f32::from_le_bytes(*bytes))
        .collect()
}
