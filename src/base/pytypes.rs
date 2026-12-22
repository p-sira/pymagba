/*
 * PyMagba is licensed under The 3-Clause BSD, see LICENSE.
 * Copyright 2025 Sira Pornsiriprasert <code@psira.me>
 */

use numpy::{PyReadonlyArray1, PyReadonlyArray2, PyUntypedArray};
use pyo3::prelude::*;
use pyo3::types::{PyList, PySequence, PyTuple};

#[cfg(feature = "stub-gen")]
use pyo3_stub_gen::{ImportRef, PyStubType, TypeInfo};

/// A wrapper for extracting 3-element arrays from Python objects.
///
/// Supports lists, tuples, and numpy arrays by converting them to a fixed-size
/// array [f64; 3] if they contain exactly 3 elements.
pub struct ArrayLike3(pub [f64; 3]);

#[cfg(feature = "stub-gen")]
impl PyStubType for ArrayLike3 {
    fn type_output() -> TypeInfo {
        TypeInfo {
            name: "numpy.typing.ArrayLike".to_string(),
            import: [pyo3_stub_gen::ImportRef::Module("numpy.typing".into())]
                .into_iter()
                .collect(),
            source_module: None,
            type_refs: std::collections::HashMap::new(),
        }
    }
}

impl<'a, 'py> FromPyObject<'a, 'py> for ArrayLike3 {
    type Error = PyErr;

    fn extract(ob: pyo3::Borrowed<'a, 'py, PyAny>) -> Result<Self, Self::Error> {
        // 1. Fast path: Extract as a 1D numpy array
        if let Ok(arr1) = ob.extract::<PyReadonlyArray1<'py, f64>>() {
            let view = arr1.as_array();
            let shape = view.shape();

            if shape[0] == 3 {
                return Ok(ArrayLike3([view[0], view[1], view[2]]));
            } else {
                return Err(pyo3::exceptions::PyValueError::new_err(format!(
                    "Expected exactly 3 elements, got shape {:?}",
                    shape
                )));
            }
        }
        if let Ok(arr1) = ob.extract::<PyReadonlyArray1<'py, f32>>() {
            let view = arr1.as_array();
            let shape = view.shape();

            if shape[0] == 3 {
                return Ok(ArrayLike3([view[0] as f64, view[1] as f64, view[2] as f64]));
            } else {
                return Err(pyo3::exceptions::PyValueError::new_err(format!(
                    "Expected exactly 3 elements, got shape {:?}",
                    shape
                )));
            }
        }

        // 2. Fallback for native Python lists: [x, y, z]
        if let Ok(list_1d) = ob.extract::<[f64; 3]>() {
            return Ok(ArrayLike3(list_1d));
        }

        // Check if it's a sequence but wrong length
        if let Ok(seq) = ob.cast::<PySequence>() {
            if seq.len().unwrap_or(0) != 3 {
                return Err(pyo3::exceptions::PyValueError::new_err(format!(
                    "Expected exactly 3 elements, got {}",
                    seq.len().unwrap_or(0)
                )));
            }
        }

        Err(pyo3::exceptions::PyTypeError::new_err(
            "Expected a 1D NumPy array of shape (3,) or a sequence of 3 floats.",
        ))
    }
}

/// Internal storage for extracted points to avoid unnecessary heap allocations.
pub enum PointsStorage<'a> {
    Borrowed(PyReadonlyArray2<'a, f64>),
    Single([nalgebra::Point3<f64>; 1]),
    Owned(Vec<nalgebra::Point3<f64>>),
}

/// A wrapper for extracting a batch of 3D points (N, 3).
///
/// Supports lists, tuples, and numpy arrays. Also handles a single 1D point
/// [x, y, z] by converting it to a single-element batch [[x, y, z]] without
/// heap allocation, and borrows C-contiguous f64 NumPy arrays zero-copy.
pub struct PointsLike<'a>(pub PointsStorage<'a>);

impl<'a> std::ops::Deref for PointsLike<'a> {
    type Target = [nalgebra::Point3<f64>];

    fn deref(&self) -> &Self::Target {
        match &self.0 {
            PointsStorage::Borrowed(array) => {
                // Extraction checked C layout and three columns. Keep the NumPy
                // borrow alive for the entire lifetime of the returned slice.
                let data = array.as_slice().expect("contiguous point array");
                unsafe { std::slice::from_raw_parts(data.as_ptr().cast(), data.len() / 3) }
            }
            PointsStorage::Single(s) => s.as_slice(),
            PointsStorage::Owned(v) => v.as_slice(),
        }
    }
}

// Keep at most one conversion buffer per calling thread. Taking ownership
// lets nested calls and multiple geometry arguments use independent storage.
type Points = Vec<nalgebra::Point3<f64>>;
thread_local! {
    static SPARE_POINTS: std::cell::Cell<Points> = const { std::cell::Cell::new(Vec::new()) };
}

fn point_buffer(n: usize) -> Points {
    let mut points = SPARE_POINTS.take();
    points.reserve(n);
    points
}

impl Drop for PointsLike<'_> {
    fn drop(&mut self) {
        if let PointsStorage::Owned(points) = &mut self.0 {
            const MAX_BYTES: usize = 4 * 1024 * 1024;
            if points.capacity() > 0
                && points.capacity() <= MAX_BYTES / size_of::<nalgebra::Point3<f64>>()
            {
                points.clear();
                SPARE_POINTS.set(std::mem::take(points));
            }
        }
    }
}

impl<'a> PointsLike<'a> {
    pub fn into_vectors(mut self) -> Vec<nalgebra::Vector3<f64>> {
        match &mut self.0 {
            PointsStorage::Owned(v) => std::mem::take(v).into_iter().map(|p| p.coords).collect(),
            _ => self.iter().map(|p| p.coords).collect(),
        }
    }

    pub fn as_slice(&self) -> &[nalgebra::Point3<f64>] {
        self
    }
}

#[cfg(feature = "stub-gen")]
impl PyStubType for PointsLike<'_> {
    fn type_output() -> TypeInfo {
        TypeInfo {
            name: "numpy.typing.ArrayLike".to_string(),
            import: [ImportRef::Module("numpy.typing".into())]
                .into_iter()
                .collect(),
            source_module: None,
            type_refs: std::collections::HashMap::new(),
        }
    }
}

impl<'a, 'py> FromPyObject<'a, 'py> for PointsLike<'py> {
    type Error = PyErr;

    fn extract(ob: pyo3::Borrowed<'a, 'py, PyAny>) -> Result<Self, Self::Error> {
        // 1. Fast path: 2D NumPy array (N, 3) f64 (batch zero-copy fast-path)
        if let Ok(arr2) = ob.extract::<PyReadonlyArray2<'py, f64>>() {
            let view = arr2.as_array();
            let shape = view.shape();

            if shape[1] == 3 {
                let n = shape[0];
                if view.is_standard_layout() {
                    return Ok(PointsLike(PointsStorage::Borrowed(arr2)));
                } else {
                    let mut pts = point_buffer(n);
                    for i in 0..n {
                        pts.push(nalgebra::Point3::new(
                            view[[i, 0]],
                            view[[i, 1]],
                            view[[i, 2]],
                        ));
                    }
                    return Ok(PointsLike(PointsStorage::Owned(pts)));
                }
            }
        }

        // 2. Fast path: 1D NumPy array (3,) f64 (scalar stack fast-path)
        if let Ok(arr1) = ob.extract::<PyReadonlyArray1<'py, f64>>() {
            let view = arr1.as_array();
            if view.shape()[0] == 3 {
                return Ok(PointsLike(PointsStorage::Single([nalgebra::Point3::new(
                    view[0], view[1], view[2],
                )])));
            }
        }

        // 3. 2D NumPy array (N, 3) f32 (batch float32)
        if let Ok(arr2) = ob.extract::<PyReadonlyArray2<'py, f32>>() {
            let view = arr2.as_array();
            let shape = view.shape();

            if shape[1] == 3 {
                let n = shape[0];
                let mut pts = point_buffer(n);
                if let Some(slice) = view.as_slice() {
                    for &[x, y, z] in slice.as_chunks::<3>().0 {
                        pts.push(nalgebra::Point3::new(x as f64, y as f64, z as f64));
                    }
                } else {
                    for i in 0..n {
                        pts.push(nalgebra::Point3::new(
                            view[[i, 0]] as f64,
                            view[[i, 1]] as f64,
                            view[[i, 2]] as f64,
                        ));
                    }
                }
                return Ok(PointsLike(PointsStorage::Owned(pts)));
            }
        }

        // 4. 1D NumPy array (3,) f32 (scalar float32)
        if let Ok(arr1) = ob.extract::<PyReadonlyArray1<'py, f32>>() {
            let view = arr1.as_array();
            if view.shape()[0] == 3 {
                return Ok(PointsLike(PointsStorage::Single([nalgebra::Point3::new(
                    view[0] as f64,
                    view[1] as f64,
                    view[2] as f64,
                )])));
            }
        }

        // 5. Native Python lists of lists: [[x, y, z], ...]
        if let Ok(rows) = ob.cast_exact::<PyList>() {
            let mut points = point_buffer(rows.len());
            for row in rows.iter() {
                let Ok(coords) = row.extract::<[f64; 3]>() else {
                    break;
                };
                points.push(nalgebra::Point3::from(coords));
            }
            if points.len() == rows.len() {
                return Ok(PointsLike(PointsStorage::Owned(points)));
            }
        } else if let Ok(list_2d) = ob.extract::<Vec<[f64; 3]>>() {
            let pts = list_2d
                .into_iter()
                .map(|p| nalgebra::Point3::new(p[0], p[1], p[2]))
                .collect();
            return Ok(PointsLike(PointsStorage::Owned(pts)));
        }

        // 6. Native Python single point / sequence: [x, y, z] or (x, y, z)
        if let Ok(single_point) = ob.extract::<ArrayLike3>() {
            let arr = single_point.0;
            return Ok(PointsLike(PointsStorage::Single([nalgebra::Point3::new(
                arr[0], arr[1], arr[2],
            )])));
        }

        Err(pyo3::exceptions::PyTypeError::new_err(
            "Expected a NumPy array of shape (3,) or (N, 3), or a compatible Python list.",
        ))
    }
}

/// A wrapper for orientation transformations.
///
/// Supports scipy.spatial.transform.Rotation objects and 4-element arrays
/// representing quaternions as [x, y, z, w].
pub struct PyRotation(pub nalgebra::UnitQuaternion<f64>);

#[cfg(feature = "stub-gen")]
impl PyStubType for PyRotation {
    fn type_output() -> TypeInfo {
        TypeInfo {
            name: "scipy.spatial.transform.Rotation | numpy.typing.ArrayLike".to_string(),
            import: [
                ImportRef::Module("scipy".into()),
                ImportRef::Module("numpy.typing".into()),
            ]
            .into_iter()
            .collect(),
            source_module: None,
            type_refs: std::collections::HashMap::new(),
        }
    }
}

/// Validates that quaternion elements are finite and non-zero norm,
/// and normalizes with scaling to prevent overflow/underflow.
pub fn validate_and_normalize_quaternion(arr: [f64; 4]) -> PyResult<nalgebra::UnitQuaternion<f64>> {
    let [x, y, z, w] = arr;
    if !x.is_finite() || !y.is_finite() || !z.is_finite() || !w.is_finite() {
        return Err(pyo3::exceptions::PyValueError::new_err(
            "Quaternion elements must be finite numbers.",
        ));
    }
    let max_val = x.abs().max(y.abs()).max(z.abs()).max(w.abs());
    if max_val == 0.0 || !max_val.is_finite() {
        return Err(pyo3::exceptions::PyValueError::new_err(
            "Quaternion norm must be non-zero and finite.",
        ));
    }
    let x_s = x / max_val;
    let y_s = y / max_val;
    let z_s = z / max_val;
    let w_s = w / max_val;
    let norm = (x_s * x_s + y_s * y_s + z_s * z_s + w_s * w_s).sqrt();
    if norm == 0.0 || !norm.is_finite() {
        return Err(pyo3::exceptions::PyValueError::new_err(
            "Quaternion norm must be non-zero and finite.",
        ));
    }
    let q = nalgebra::Quaternion::new(w_s / norm, x_s / norm, y_s / norm, z_s / norm);
    Ok(nalgebra::UnitQuaternion::from_quaternion(q))
}

/// Validates that axis elements are finite and non-zero norm,
/// and normalizes with scaling to prevent overflow/underflow.
pub fn validate_and_normalize_axis(axis: [f64; 3]) -> PyResult<nalgebra::Vector3<f64>> {
    let [x, y, z] = axis;
    if !x.is_finite() || !y.is_finite() || !z.is_finite() {
        return Err(pyo3::exceptions::PyValueError::new_err(
            "Sensitive axis must be finite numbers.",
        ));
    }
    let max_val = x.abs().max(y.abs()).max(z.abs());
    if max_val == 0.0 || !max_val.is_finite() {
        return Err(pyo3::exceptions::PyValueError::new_err(
            "Sensitive axis must be finite and non-zero.",
        ));
    }
    let x_s = x / max_val;
    let y_s = y / max_val;
    let z_s = z / max_val;
    let norm = (x_s * x_s + y_s * y_s + z_s * z_s).sqrt();
    if norm == 0.0 || !norm.is_finite() {
        return Err(pyo3::exceptions::PyValueError::new_err(
            "Sensitive axis must be finite and non-zero.",
        ));
    }
    Ok(nalgebra::Vector3::new(x_s / norm, y_s / norm, z_s / norm))
}

impl<'a, 'py> FromPyObject<'a, 'py> for PyRotation {
    type Error = PyErr;

    fn extract(ob: pyo3::Borrowed<'a, 'py, PyAny>) -> Result<Self, Self::Error> {
        // 0. Scipy Rotation: check it first so it does not pay for the failed
        //    NumPy/sequence extraction attempts below. NumPy arrays, lists and
        //    tuples skip the `hasattr` lookup entirely.
        let is_array_or_seq = ob.is_instance_of::<PyUntypedArray>()
            || ob.is_instance_of::<PyList>()
            || ob.is_instance_of::<PyTuple>();
        if !is_array_or_seq && ob.hasattr("as_quat")? {
            let as_quat = ob.call_method0("as_quat")?;
            if let Ok(arr1) = as_quat.extract::<PyReadonlyArray1<'py, f64>>() {
                let view = arr1.as_array();
                if view.shape()[0] == 4 {
                    if let Some(slice) = view.as_slice() {
                        return validate_and_normalize_quaternion([
                            slice[0], slice[1], slice[2], slice[3],
                        ])
                        .map(PyRotation);
                    } else {
                        return validate_and_normalize_quaternion([
                            view[0], view[1], view[2], view[3],
                        ])
                        .map(PyRotation);
                    }
                }
            }
            if let Ok(arr) = as_quat.extract::<[f64; 4]>() {
                return validate_and_normalize_quaternion(arr).map(PyRotation);
            }
        }

        // 1. Fast path: 1D NumPy array [x, y, z, w] f64 (Zero-copy slice read)
        if let Ok(arr1) = ob.extract::<PyReadonlyArray1<'py, f64>>() {
            let view = arr1.as_array();
            if view.shape()[0] == 4 {
                if let Some(slice) = view.as_slice() {
                    return validate_and_normalize_quaternion([
                        slice[0], slice[1], slice[2], slice[3],
                    ])
                    .map(PyRotation);
                } else {
                    return validate_and_normalize_quaternion([view[0], view[1], view[2], view[3]])
                        .map(PyRotation);
                }
            }
        }

        // 2. Fast path: 1D NumPy array [x, y, z, w] f32
        if let Ok(arr1) = ob.extract::<PyReadonlyArray1<'py, f32>>() {
            let view = arr1.as_array();
            if view.shape()[0] == 4 {
                if let Some(slice) = view.as_slice() {
                    return validate_and_normalize_quaternion([
                        slice[0] as f64,
                        slice[1] as f64,
                        slice[2] as f64,
                        slice[3] as f64,
                    ])
                    .map(PyRotation);
                } else {
                    return validate_and_normalize_quaternion([
                        view[0] as f64,
                        view[1] as f64,
                        view[2] as f64,
                        view[3] as f64,
                    ])
                    .map(PyRotation);
                }
            }
        }

        // 3. Fast path: Native Python list or tuple (e.g., [x, y, z, w])
        if let Ok(arr) = ob.extract::<[f64; 4]>() {
            return validate_and_normalize_quaternion(arr).map(PyRotation);
        }

        Err(pyo3::exceptions::PyTypeError::new_err(
            "Expected scipy.spatial.transform.Rotation, a (4,) NumPy array, or a 4-element list/tuple [x, y, z, w]."
        ))
    }
}

impl PyRotation {
    pub fn into_scipy_rotation<'py>(self, py: Python<'py>) -> PyResult<Bound<'py, PyAny>> {
        let sc = py.import("scipy.spatial.transform")?;
        let rot_cls = sc.getattr("Rotation")?;
        let q = self.0.into_inner();
        let quat = [q.i, q.j, q.k, q.w];
        rot_cls.call_method1("from_quat", (quat,))
    }
}

/// A wrapper for extracting a batch of faces (F, 3).
///
/// Supports lists, tuples, and numpy arrays.
pub struct FacesLike(pub Vec<[usize; 3]>);

#[cfg(feature = "stub-gen")]
impl PyStubType for FacesLike {
    fn type_output() -> TypeInfo {
        TypeInfo {
            name: "numpy.typing.ArrayLike".to_string(),
            import: [ImportRef::Module("numpy.typing".into())]
                .into_iter()
                .collect(),
            source_module: None,
            type_refs: std::collections::HashMap::new(),
        }
    }
}

impl<'a, 'py> FromPyObject<'a, 'py> for FacesLike {
    type Error = PyErr;

    fn extract(ob: pyo3::Borrowed<'a, 'py, PyAny>) -> Result<Self, Self::Error> {
        // 1. Try extracting as an F x 3 numpy array
        if let Ok(arr2) = ob.extract::<PyReadonlyArray2<'py, i64>>() {
            let view = arr2.as_array();
            let shape = view.shape();

            if shape[1] == 3 {
                let n = shape[0];
                let mut faces = Vec::with_capacity(n);
                for i in 0..n {
                    faces.push([
                        view[[i, 0]] as usize,
                        view[[i, 1]] as usize,
                        view[[i, 2]] as usize,
                    ]);
                }
                return Ok(FacesLike(faces));
            }
        }

        // 2. Try unsigned 64-bit array (some mesh libraries might return unsigned)
        if let Ok(arr2) = ob.extract::<PyReadonlyArray2<'py, u64>>() {
            let view = arr2.as_array();
            let shape = view.shape();

            if shape[1] == 3 {
                let n = shape[0];
                let mut faces = Vec::with_capacity(n);
                for i in 0..n {
                    faces.push([
                        view[[i, 0]] as usize,
                        view[[i, 1]] as usize,
                        view[[i, 2]] as usize,
                    ]);
                }
                return Ok(FacesLike(faces));
            }
        }

        // 3. Try integer 32-bit array
        if let Ok(arr2) = ob.extract::<PyReadonlyArray2<'py, i32>>() {
            let view = arr2.as_array();
            let shape = view.shape();

            if shape[1] == 3 {
                let n = shape[0];
                let mut faces = Vec::with_capacity(n);
                for i in 0..n {
                    faces.push([
                        view[[i, 0]] as usize,
                        view[[i, 1]] as usize,
                        view[[i, 2]] as usize,
                    ]);
                }
                return Ok(FacesLike(faces));
            }
        }

        // 4. Native Python lists of lists: [[i, j, k], ...]
        if let Ok(list_2d) = ob.extract::<Vec<[usize; 3]>>() {
            return Ok(FacesLike(list_2d));
        }

        // 5. Try 1D flat python list [i, j, k]
        if let Ok(single_face) = ob.extract::<[usize; 3]>() {
            return Ok(FacesLike(vec![single_face]));
        }

        Err(pyo3::exceptions::PyTypeError::new_err(
            "Expected a NumPy array of integers of shape (F, 3), or a compatible Python list.",
        ))
    }
}
