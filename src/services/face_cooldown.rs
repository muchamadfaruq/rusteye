use std::collections::HashMap;
use std::time::{Duration, Instant};

use crate::domain::DetectedFace;

#[derive(Debug, Default)]
struct CameraCooldownState {
    last_saved_at: Option<Instant>,
    last_face_count: usize,
    last_centroids: Vec<(f32, f32)>,
    recent_embeddings: Vec<(Vec<f32>, Instant)>,
    consecutive_empty_scans: u32,
}

fn cosine_similarity(a: &[f32], b: &[f32]) -> f32 {
    if a.is_empty() || a.len() != b.len() {
        return 0.0;
    }
    let mut dot = 0.0f32;
    let mut na = 0.0f32;
    let mut nb = 0.0f32;
    for (&x, &y) in a.iter().zip(b.iter()) {
        dot += x * y;
        na += x * x;
        nb += y * y;
    }
    let denom = na.sqrt() * nb.sqrt();
    if denom <= 1e-6 {
        0.0
    } else {
        dot / denom
    }
}

fn similarity_threshold(dim: usize) -> f32 {
    // OpenCV SFace 128-dim standard cosine threshold is 0.363;
    // 64-dim grayscale fallback uses a stricter threshold (0.85).
    if dim >= 128 {
        0.363
    } else {
        0.85
    }
}

/// Smart & identity-aware per-camera face cooldown policy (SRP):
/// - Resets cooldown immediately when no face is present (presence reset)
/// - Compares face embeddings (SFace 128-dim or 64-dim fallback) so a different person
///   is captured immediately even if standing in the exact same spot during cooldown
/// - Falls back to face count / centroid region checks when embeddings are unavailable
#[derive(Debug, Default)]
pub struct FaceCooldownTracker {
    states: HashMap<String, CameraCooldownState>,
}

impl FaceCooldownTracker {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn evaluate(
        &mut self,
        camera_id: &str,
        faces: &[DetectedFace],
        cooldown: Duration,
        now: Instant,
    ) -> bool {
        let state = self.states.entry(camera_id.to_string()).or_default();

        // Prune expired embeddings
        state
            .recent_embeddings
            .retain(|(_, ts)| now.duration_since(*ts) < cooldown);

        if faces.is_empty() {
            state.consecutive_empty_scans = state.consecutive_empty_scans.saturating_add(1);
            if state.consecutive_empty_scans >= 1 {
                state.last_saved_at = None;
                state.last_face_count = 0;
                state.last_centroids.clear();
                state.recent_embeddings.clear();
            }
            return false;
        }

        state.consecutive_empty_scans = 0;
        let current_centroids: Vec<(f32, f32)> = faces
            .iter()
            .map(|f| (f.x as f32 + f.w as f32 * 0.5, f.y as f32 + f.h as f32 * 0.5))
            .collect();

        let has_embeddings = faces.iter().any(|f| !f.embedding.is_empty());

        let should_save = if has_embeddings {
            // Identity-aware check: save if ANY detected face does not match an active embedding
            faces.iter().any(|f| {
                if f.embedding.is_empty() {
                    return false;
                }
                let thresh = similarity_threshold(f.embedding.len());
                !state
                    .recent_embeddings
                    .iter()
                    .any(|(prev_emb, _)| cosine_similarity(&f.embedding, prev_emb) >= thresh)
            })
        } else {
            let cooldown_expired = match state.last_saved_at {
                None => true,
                Some(prev) => now.duration_since(prev) >= cooldown,
            };
            let more_faces = faces.len() > state.last_face_count;
            let new_region_face = !state.last_centroids.is_empty()
                && faces.iter().zip(current_centroids.iter()).any(|(f, &(cx, cy))| {
                    let threshold = (f.w.max(f.h) as f32 * 1.5).max(80.0);
                    let threshold_sq = threshold * threshold;
                    state.last_centroids.iter().all(|&(px, py)| {
                        let dx = cx - px;
                        let dy = cy - py;
                        dx * dx + dy * dy > threshold_sq
                    })
                });
            cooldown_expired || more_faces || new_region_face
        };

        if should_save {
            state.last_saved_at = Some(now);
            state.last_face_count = faces.len();
            state.last_centroids = current_centroids;
            for f in faces {
                if !f.embedding.is_empty() {
                    state.recent_embeddings.push((f.embedding.clone(), now));
                }
            }
            true
        } else {
            false
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn face_at(x: u32, y: u32, size: u32) -> DetectedFace {
        DetectedFace {
            x,
            y,
            w: size,
            h: size,
            score: 0.9,
            crop_jpeg: vec![],
            embedding: vec![],
        }
    }

    fn face_with_emb(x: u32, y: u32, emb: Vec<f32>) -> DetectedFace {
        DetectedFace {
            x,
            y,
            w: 80,
            h: 80,
            score: 0.92,
            crop_jpeg: vec![],
            embedding: emb,
        }
    }

    #[test]
    fn suppresses_duplicate_same_person_during_cooldown() {
        let mut tracker = FaceCooldownTracker::new();
        let t0 = Instant::now();
        let cd = Duration::from_secs(15);

        assert!(tracker.evaluate("cam1", &[face_at(100, 100, 80)], cd, t0));
        assert!(!tracker.evaluate(
            "cam1",
            &[face_at(115, 105, 80)],
            cd,
            t0 + Duration::from_secs(3)
        ));
        assert!(tracker.evaluate(
            "cam1",
            &[face_at(115, 105, 80)],
            cd,
            t0 + Duration::from_secs(16)
        ));
    }

    #[test]
    fn resets_cooldown_immediately_when_frame_becomes_empty() {
        let mut tracker = FaceCooldownTracker::new();
        let t0 = Instant::now();
        let cd = Duration::from_secs(15);

        assert!(tracker.evaluate("cam1", &[face_at(100, 100, 80)], cd, t0));
        assert!(!tracker.evaluate("cam1", &[], cd, t0 + Duration::from_secs(2)));
        assert!(tracker.evaluate(
            "cam1",
            &[face_at(105, 100, 80)],
            cd,
            t0 + Duration::from_secs(4)
        ));
    }

    #[test]
    fn saves_immediately_when_additional_face_enters_during_cooldown() {
        let mut tracker = FaceCooldownTracker::new();
        let t0 = Instant::now();
        let cd = Duration::from_secs(15);

        assert!(tracker.evaluate("cam1", &[face_at(100, 100, 80)], cd, t0));
        assert!(tracker.evaluate(
            "cam1",
            &[face_at(100, 100, 80), face_at(350, 120, 80)],
            cd,
            t0 + Duration::from_secs(3)
        ));
    }

    #[test]
    fn saves_when_face_appears_in_new_position_during_cooldown() {
        let mut tracker = FaceCooldownTracker::new();
        let t0 = Instant::now();
        let cd = Duration::from_secs(15);

        assert!(tracker.evaluate("cam1", &[face_at(100, 100, 80)], cd, t0));
        assert!(tracker.evaluate(
            "cam1",
            &[face_at(500, 120, 80)],
            cd,
            t0 + Duration::from_secs(3)
        ));
    }

    #[test]
    fn captures_different_person_at_same_spot_via_embeddings() {
        let mut tracker = FaceCooldownTracker::new();
        let t0 = Instant::now();
        let cd = Duration::from_secs(15);

        let mut person_a = vec![0.0f32; 128];
        person_a[0] = 1.0;
        let mut person_b = vec![0.0f32; 128];
        person_b[1] = 1.0;

        // Person A detected at (100, 100)
        assert!(tracker.evaluate("cam1", &[face_with_emb(100, 100, person_a.clone())], cd, t0));
        // Same Person A 2 seconds later -> suppressed
        assert!(!tracker.evaluate(
            "cam1",
            &[face_with_emb(100, 100, person_a)],
            cd,
            t0 + Duration::from_secs(2)
        ));
        // Different Person B at the exact same spot 3 seconds later -> MUST be captured!
        assert!(tracker.evaluate(
            "cam1",
            &[face_with_emb(100, 100, person_b)],
            cd,
            t0 + Duration::from_secs(3)
        ));
    }
}
