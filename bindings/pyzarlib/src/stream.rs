use crate::{content_aead, encoding_options, parse_encryption_scope, password_set, runtime_error};
use pyo3::exceptions::{PyTypeError, PyValueError};
use pyo3::prelude::*;
use pyo3::types::{PyBool, PyBytes};
use std::collections::HashMap;
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::sync::{Arc, Mutex};
use zarlib::operations::{self, StreamBlockId, StreamEncryption, StreamInput};

type CallbackError = Arc<Mutex<Option<PyErr>>>;

struct PythonStream {
    object: Py<PyAny>,
    error: CallbackError,
}

impl PythonStream {
    fn call<T>(
        &self,
        f: impl FnOnce(Python<'_>, &Bound<'_, PyAny>) -> PyResult<T>,
    ) -> io::Result<T> {
        Python::attach(|py| match f(py, self.object.bind(py)) {
            Ok(value) => Ok(value),
            Err(error) => {
                let mut first = self.error.lock().expect("callback error lock poisoned");
                if first.is_none() {
                    *first = Some(error);
                }
                Err(io::Error::other("Python stream callback failed"))
            }
        })
    }
}

impl Read for PythonStream {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if buf.is_empty() {
            return Ok(0);
        }
        self.call(|_, object| {
            let result = object.call_method1("read", (buf.len(),))?;
            let bytes = result
                .cast::<PyBytes>()
                .map_err(|_| PyTypeError::new_err("stream read() must return bytes"))?
                .as_bytes();
            if bytes.len() > buf.len() {
                return Err(PyValueError::new_err(
                    "stream read() returned too many bytes",
                ));
            }
            buf[..bytes.len()].copy_from_slice(bytes);
            Ok(bytes.len())
        })
    }
}

impl Write for PythonStream {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        if buf.is_empty() {
            return Ok(0);
        }
        self.call(|py, object| {
            let result = object.call_method1("write", (PyBytes::new(py, buf),))?;
            if result.is_instance_of::<PyBool>() {
                return Err(PyTypeError::new_err(
                    "stream write() must return an integer byte count",
                ));
            }
            let count = result.extract::<usize>().map_err(|_| {
                PyTypeError::new_err("stream write() must return a nonnegative integer byte count")
            })?;
            if count == 0 || count > buf.len() {
                return Err(PyValueError::new_err(
                    "stream write() returned an invalid byte count",
                ));
            }
            Ok(count)
        })
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

impl Seek for PythonStream {
    fn seek(&mut self, pos: SeekFrom) -> io::Result<u64> {
        self.call(|_, object| {
            let result = match pos {
                SeekFrom::Start(offset) => object.call_method1("seek", (offset, 0))?,
                SeekFrom::Current(offset) => object.call_method1("seek", (offset, 1))?,
                SeekFrom::End(offset) => object.call_method1("seek", (offset, 2))?,
            };
            if result.is_instance_of::<PyBool>() {
                return Err(PyTypeError::new_err(
                    "stream seek() must return an integer position",
                ));
            }
            result.extract::<u64>().map_err(|_| {
                PyTypeError::new_err("stream seek() must return a nonnegative integer position")
            })
        })
    }
}

fn finish<T>(result: Result<T, String>, error: &CallbackError) -> PyResult<T> {
    if let Some(error) = error.lock().expect("callback error lock poisoned").take() {
        return Err(error);
    }
    result.map_err(runtime_error)
}

struct PythonTransport(PythonStream);

impl Read for PythonTransport {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        self.0.read(buf)
    }
}

impl Write for PythonTransport {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.0.write(buf)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.0.call(|_, object| {
            object.call_method0("flush")?;
            Ok(())
        })
    }
}

type PythonBlockId = (Vec<u8>, u32);

fn block_id(value: Option<PythonBlockId>) -> PyResult<Option<StreamBlockId>> {
    value
        .map(|(stream_id, block_index)| {
            let stream_id = stream_id
                .try_into()
                .map_err(|_| PyValueError::new_err("stream ID must contain exactly 16 bytes"))?;
            Ok(StreamBlockId {
                stream_id,
                block_index,
            })
        })
        .transpose()
}

fn python_block_id<'py>(
    py: Python<'py>,
    value: Option<StreamBlockId>,
) -> Option<(Bound<'py, PyBytes>, u32)> {
    value.map(|id| (PyBytes::new(py, &id.stream_id), id.block_index))
}

/// A checksummed, compressed, bidirectional transport over a Python binary stream.
#[pyclass(name = "CompressedStream")]
pub(crate) struct PythonCompressedStream {
    stream: Option<operations::CompressedStream<PythonTransport>>,
    error: CallbackError,
}

#[pymethods]
impl PythonCompressedStream {
    #[new]
    #[pyo3(signature = (stream, *, legacy = false, next_write = None, next_read = None))]
    fn new(
        stream: Py<PyAny>,
        legacy: bool,
        next_write: Option<PythonBlockId>,
        next_read: Option<PythonBlockId>,
    ) -> PyResult<Self> {
        if legacy && (next_write.is_some() || next_read.is_some()) {
            return Err(PyValueError::new_err("legacy streams cannot be resumed"));
        }
        let next_write = block_id(next_write)?;
        let next_read = block_id(next_read)?;
        let error = Arc::new(Mutex::new(None));
        let inner = PythonTransport(PythonStream {
            object: stream,
            error: error.clone(),
        });
        let stream = if legacy {
            operations::CompressedStream::new_legacy(inner)
        } else {
            operations::CompressedStream::resume(inner, next_write, next_read)
        };
        Ok(Self {
            stream: Some(stream),
            error,
        })
    }

    /// Reads up to size bytes. An empty result indicates EOF.
    fn read<'py>(&mut self, py: Python<'py>, size: usize) -> PyResult<Bound<'py, PyBytes>> {
        let stream = self
            .stream
            .as_mut()
            .ok_or_else(|| PyValueError::new_err("stream is finished"))?;
        let mut bytes = vec![0; size.min(operations::COMPRESSED_STREAM_BLOCK_SIZE)];
        let result = py.detach(|| stream.read(&mut bytes).map_err(|e| e.to_string()));
        let count = finish(result, &self.error)?;
        Ok(PyBytes::new(py, &bytes[..count]))
    }

    /// Buffers bytes and returns the number accepted; large writes may be partial.
    fn write(&mut self, py: Python<'_>, data: &[u8]) -> PyResult<usize> {
        let stream = self
            .stream
            .as_mut()
            .ok_or_else(|| PyValueError::new_err("stream is finished"))?;
        let result = py.detach(|| stream.write(data).map_err(|e| e.to_string()));
        finish(result, &self.error)
    }

    /// Emits buffered blocks and flushes the underlying transport.
    fn flush(&mut self, py: Python<'_>) -> PyResult<()> {
        let stream = self
            .stream
            .as_mut()
            .ok_or_else(|| PyValueError::new_err("stream is finished"))?;
        let result = py.detach(|| stream.flush().map_err(|e| e.to_string()));
        finish(result, &self.error)
    }

    /// Flushes and returns the underlying object without closing it.
    fn finish(&mut self, py: Python<'_>) -> PyResult<Py<PyAny>> {
        let stream = self
            .stream
            .take()
            .ok_or_else(|| PyValueError::new_err("stream is finished"))?;
        let result = py.detach(|| stream.finish().map_err(|e| e.to_string()));
        Ok(finish(result, &self.error)?.0.object)
    }

    fn last_written_block<'py>(
        &self,
        py: Python<'py>,
    ) -> PyResult<Option<(Bound<'py, PyBytes>, u32)>> {
        let stream = self
            .stream
            .as_ref()
            .ok_or_else(|| PyValueError::new_err("stream is finished"))?;
        Ok(python_block_id(py, stream.last_written_block()))
    }

    fn last_read_block<'py>(
        &self,
        py: Python<'py>,
    ) -> PyResult<Option<(Bound<'py, PyBytes>, u32)>> {
        let stream = self
            .stream
            .as_ref()
            .ok_or_else(|| PyValueError::new_err("stream is finished"))?;
        Ok(python_block_id(py, stream.last_read_block()))
    }

    fn next_write_block<'py>(
        &self,
        py: Python<'py>,
    ) -> PyResult<Option<(Bound<'py, PyBytes>, u32)>> {
        let stream = self
            .stream
            .as_ref()
            .ok_or_else(|| PyValueError::new_err("stream is finished"))?;
        Ok(python_block_id(py, stream.next_write_block()))
    }
}

#[pyfunction]
#[pyo3(signature = (archive, inputs, *, block_size = 8388608, compression_level = 3, password = None, aead = "aes-256-gcm", encryption_scope = "header-and-data"))]
#[allow(clippy::too_many_arguments)]
pub(crate) fn create_archive_from_streams(
    py: Python<'_>,
    archive: Py<PyAny>,
    inputs: Vec<(String, Py<PyAny>)>,
    block_size: usize,
    compression_level: i32,
    password: Option<Vec<u8>>,
    aead: &str,
    encryption_scope: &str,
) -> PyResult<()> {
    let options = encoding_options(block_size, compression_level)?;
    if block_size == 0 {
        return Err(PyValueError::new_err(
            "streaming block_size must be between 64 KiB and 32 MiB",
        ));
    }
    let algorithm = content_aead(aead)?;
    let scope = parse_encryption_scope(encryption_scope)?;
    let error = Arc::new(Mutex::new(None));
    let mut archive = PythonStream {
        object: archive,
        error: error.clone(),
    };
    let mut streams: Vec<_> = inputs
        .into_iter()
        .map(|(path, object)| {
            (
                path,
                PythonStream {
                    object,
                    error: error.clone(),
                },
            )
        })
        .collect();
    let result = py.detach(|| {
        let mut inputs: Vec<_> = streams
            .iter_mut()
            .map(|(path, reader)| StreamInput { path, reader })
            .collect();
        let encryption = password.as_deref().map(|password| StreamEncryption {
            password,
            algorithm,
            scope,
        });
        operations::create_archive_from_readers(&mut archive, &mut inputs, options, encryption)
            .map_err(|error| error.to_string())
    });
    finish(result, &error)
}

#[pyfunction]
#[pyo3(signature = (archive, path, output, *, to = None, password = None, passwords = None))]
pub(crate) fn extract_file_to_stream(
    py: Python<'_>,
    archive: Py<PyAny>,
    path: String,
    output: Py<PyAny>,
    to: Option<String>,
    password: Option<Vec<u8>>,
    passwords: Option<HashMap<String, Vec<u8>>>,
) -> PyResult<u64> {
    let passwords = password_set(password, passwords)?;
    let error = Arc::new(Mutex::new(None));
    let mut archive = PythonStream {
        object: archive,
        error: error.clone(),
    };
    let mut output = PythonStream {
        object: output,
        error: error.clone(),
    };
    let result = py.detach(|| {
        operations::extract_single_file_to_writer(
            &mut archive,
            &path,
            &mut output,
            &passwords,
            to.as_deref(),
        )
        .map_err(|error| error.to_string())
    });
    finish(result, &error)
}
