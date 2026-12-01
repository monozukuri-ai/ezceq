//! Python interface to the CEQ reader.

use ezceq_core::{CeqError as CoreError, ReadOptions, TextEncoding};
use pyo3::exceptions::{PyException, PyKeyError, PyValueError};
use pyo3::prelude::*;
use pyo3::types::{PyBytes, PyModule};

pyo3::create_exception!(_core, CeqError, PyException);
pyo3::create_exception!(_core, InvalidHeaderError, CeqError);
pyo3::create_exception!(_core, UnsupportedVersionError, CeqError);

#[pyclass(module = "ezceq._core", frozen)]
struct CeqDocument(ezceq_core::CeqDocument);

#[pymethods]
impl CeqDocument {
    fn to_dict<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, PyAny>> {
        Ok(pythonize::pythonize(py, &self.0)?)
    }

    fn to_json(&self) -> PyResult<String> {
        serde_json::to_string(&self.0).map_err(|error| PyValueError::new_err(error.to_string()))
    }

    fn raw_record<'py>(&self, py: Python<'py>, start_line: usize) -> PyResult<Bound<'py, PyBytes>> {
        let raw = self
            .0
            .raw_record(start_line)
            .ok_or_else(|| PyKeyError::new_err(start_line))?;
        Ok(PyBytes::new(py, raw))
    }

    #[getter]
    fn has_errors(&self) -> bool {
        self.0.has_errors()
    }
}

#[pyfunction]
#[pyo3(signature = (data, *, encoding))]
fn read_ceq(py: Python<'_>, data: &[u8], encoding: &str) -> PyResult<CeqDocument> {
    let encoding = match encoding.to_ascii_lowercase().as_str() {
        "cp932" => TextEncoding::Cp932,
        "utf-8" => TextEncoding::Utf8,
        _ => return Err(PyValueError::new_err("encoding must be 'cp932' or 'utf-8'")),
    };
    py.detach(|| ezceq_core::read_ceq(data, &ReadOptions { encoding }))
        .map(CeqDocument)
        .map_err(|error| match error {
            CoreError::InvalidHeader { .. } => InvalidHeaderError::new_err(error.to_string()),
            CoreError::UnsupportedVersion(_) => UnsupportedVersionError::new_err(error.to_string()),
        })
}

#[pymodule]
fn _core(m: &Bound<'_, PyModule>) -> PyResult<()> {
    let py = m.py();
    m.add("CeqError", py.get_type::<CeqError>())?;
    m.add("InvalidHeaderError", py.get_type::<InvalidHeaderError>())?;
    m.add(
        "UnsupportedVersionError",
        py.get_type::<UnsupportedVersionError>(),
    )?;
    m.add_class::<CeqDocument>()?;
    m.add_function(wrap_pyfunction!(read_ceq, m)?)?;
    Ok(())
}
