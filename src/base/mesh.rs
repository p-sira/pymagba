/*
 * PyMagba is licensed under The 3-Clause BSD, see LICENSE.
 * Copyright 2025 Sira Pornsiriprasert <code@psira.me>
 */

use std::sync::{Arc, Mutex};

use nalgebra::Vector3;
use pyo3::prelude::*;

const MAX_CACHE_ENTRIES: usize = 8;
const MAX_TOTAL_FACES: usize = 200_000;
const MAX_SINGLE_MESH_FACES: usize = 150_000;
const MAX_SINGLE_MESH_VERTICES: usize = 3 * MAX_SINGLE_MESH_FACES;

struct MeshCacheEntry {
    vertices: Box<[Vector3<f64>]>,
    faces: Box<[[usize; 3]]>,
    trimesh: Arc<magba::base::mesh::TriMesh<f64>>,
}

struct MeshCache {
    entries: Vec<MeshCacheEntry>,
}

impl MeshCache {
    fn total_faces(&self) -> usize {
        self.entries.iter().map(|e| e.faces.len()).sum()
    }
}

static MESH_CACHE: std::sync::LazyLock<Mutex<MeshCache>> = std::sync::LazyLock::new(|| {
    Mutex::new(MeshCache {
        entries: Vec::new(),
    })
});

pub fn get_or_build_trimesh(
    verts: Vec<Vector3<f64>>,
    faces: Vec<[usize; 3]>,
) -> PyResult<Arc<magba::base::mesh::TriMesh<f64>>> {
    if let Ok(mut guard) = MESH_CACHE.lock() {
        // Sampling misses interior edits. Compare the original input before
        // reusing a mesh, including the order of faces used by sheet currents.
        if let Some(i) = guard.entries.iter().position(|entry| {
            entry.vertices.len() == verts.len()
                && entry.faces.as_ref() == faces
                && entry.vertices.as_ref() == verts
        }) {
            let entry = guard.entries.remove(i);
            let trimesh = Arc::clone(&entry.trimesh);
            guard.entries.insert(0, entry);
            return Ok(trimesh);
        }
    }

    let trimesh = magba::base::mesh::TriMesh::new(verts.iter().copied(), faces.iter().copied())
        .map_err(|e| pyo3::exceptions::PyValueError::new_err(format!("{:?}", e)))?;
    let trimesh_arc = Arc::new(trimesh);

    if faces.len() <= MAX_SINGLE_MESH_FACES && verts.len() <= MAX_SINGLE_MESH_VERTICES {
        if let Ok(mut guard) = MESH_CACHE.lock() {
            while !guard.entries.is_empty()
                && (guard.entries.len() >= MAX_CACHE_ENTRIES
                    || guard.total_faces() + faces.len() > MAX_TOTAL_FACES)
            {
                guard.entries.pop();
            }
            guard.entries.insert(
                0,
                MeshCacheEntry {
                    vertices: verts.into_boxed_slice(),
                    faces: faces.into_boxed_slice(),
                    trimesh: Arc::clone(&trimesh_arc),
                },
            );
        }
    }

    Ok(trimesh_arc)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn valid_tetrahedron(offset: f64) -> (Vec<Vector3<f64>>, Vec<[usize; 3]>) {
        let verts = vec![
            Vector3::new(offset, 0.0, 0.0),
            Vector3::new(offset + 1.0, 0.0, 0.0),
            Vector3::new(offset, 1.0, 0.0),
            Vector3::new(offset, 0.0, 1.0),
        ];
        let faces = vec![[0, 2, 1], [0, 1, 3], [0, 3, 2], [1, 2, 3]];
        (verts, faces)
    }

    #[test]
    fn interior_vertex_edit_invalidates_large_mesh() {
        let mut vertices = Vec::new();
        let mut faces = Vec::new();
        for i in 0..33 {
            let (v, f) = valid_tetrahedron(10.0 * i as f64);
            let offset = vertices.len();
            vertices.extend(v);
            faces.extend(f.into_iter().map(|face| face.map(|idx| idx + offset)));
        }
        let first = get_or_build_trimesh(vertices.clone(), faces.clone()).unwrap();
        vertices[1].x += 0.1;
        let edited = get_or_build_trimesh(vertices, faces).unwrap();
        assert!(!Arc::ptr_eq(&first, &edited));
    }

    #[test]
    fn test_cache_hit_returns_same_arc() {
        let (v, f) = valid_tetrahedron(5.0);
        let arc1 = get_or_build_trimesh(v.clone(), f.clone()).expect("failed to build trimesh");
        let arc2 = get_or_build_trimesh(v, f).expect("failed to hit cache");
        assert!(Arc::ptr_eq(&arc1, &arc2));
    }
}
