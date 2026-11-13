//! Benchmark-only binding to an existing SQLite library, without a C compiler.
//! Signatures follow sqlite.org/c3ref; handles and loaded code outlive all uses.
use libloading::Library;
use serde_json::Value;
use std::ffi::{c_char, c_int, c_void, CStr, CString};
use std::io;
use std::path::Path;
use std::ptr;

type Handle = *mut c_void;
type Callback =
    Option<unsafe extern "C" fn(*mut c_void, c_int, *mut *mut c_char, *mut *mut c_char) -> c_int>;
type Destructor = Option<unsafe extern "C" fn(*mut c_void)>;
fn error(e: impl std::fmt::Display) -> io::Error {
    io::Error::other(e.to_string())
}
struct Api {
    initialize: unsafe extern "C" fn() -> c_int,
    shutdown: unsafe extern "C" fn() -> c_int,
    open: unsafe extern "C" fn(*const c_char, *mut Handle, c_int, *const c_char) -> c_int,
    close: unsafe extern "C" fn(Handle) -> c_int,
    prepare: unsafe extern "C" fn(
        Handle,
        *const c_char,
        c_int,
        *mut Handle,
        *mut *const c_char,
    ) -> c_int,
    bind: unsafe extern "C" fn(Handle, c_int, *const c_char, c_int, Destructor) -> c_int,
    step: unsafe extern "C" fn(Handle) -> c_int,
    text: unsafe extern "C" fn(Handle, c_int) -> *const u8,
    bytes: unsafe extern "C" fn(Handle, c_int) -> c_int,
    columns: unsafe extern "C" fn(Handle) -> c_int,
    reset: unsafe extern "C" fn(Handle) -> c_int,
    clear: unsafe extern "C" fn(Handle) -> c_int,
    finalize: unsafe extern "C" fn(Handle) -> c_int,
    message: unsafe extern "C" fn(Handle) -> *const c_char,
    exec: unsafe extern "C" fn(
        Handle,
        *const c_char,
        Callback,
        *mut c_void,
        *mut *mut c_char,
    ) -> c_int,
    version: unsafe extern "C" fn() -> *const c_char,
    _library: Library,
}
impl Api {
    unsafe fn load(path: &Path) -> io::Result<Self> {
        let library = Library::new(path).map_err(error)?;
        Ok(Self {
            initialize: *library.get(b"sqlite3_initialize\0").map_err(error)?,
            shutdown: *library.get(b"sqlite3_shutdown\0").map_err(error)?,
            open: *library.get(b"sqlite3_open_v2\0").map_err(error)?,
            close: *library.get(b"sqlite3_close_v2\0").map_err(error)?,
            prepare: *library.get(b"sqlite3_prepare_v2\0").map_err(error)?,
            bind: *library.get(b"sqlite3_bind_text\0").map_err(error)?,
            step: *library.get(b"sqlite3_step\0").map_err(error)?,
            text: *library.get(b"sqlite3_column_text\0").map_err(error)?,
            bytes: *library.get(b"sqlite3_column_bytes\0").map_err(error)?,
            columns: *library.get(b"sqlite3_column_count\0").map_err(error)?,
            reset: *library.get(b"sqlite3_reset\0").map_err(error)?,
            clear: *library.get(b"sqlite3_clear_bindings\0").map_err(error)?,
            finalize: *library.get(b"sqlite3_finalize\0").map_err(error)?,
            message: *library.get(b"sqlite3_errmsg\0").map_err(error)?,
            exec: *library.get(b"sqlite3_exec\0").map_err(error)?,
            version: *library.get(b"sqlite3_libversion\0").map_err(error)?,
            _library: library,
        })
    }
}
pub struct Connection {
    api: Api,
    handle: Handle,
    trace: bool,
}
impl Connection {
    pub fn open(library: &Path, path: &Path) -> io::Result<Self> {
        let trace = std::env::var_os("FLASHDB_SQLITE_TRACE").is_some();
        if trace {
            eprintln!("sqlite: loading library");
        }
        let api = unsafe { Api::load(library)? };
        if trace {
            eprintln!("sqlite: library loaded; initializing");
        }
        let initialized = unsafe { (api.initialize)() };
        if initialized != 0 {
            return Err(error(format!("SQLite initialization: {initialized}")));
        }
        let path = CString::new(
            path.to_str()
                .ok_or_else(|| error("SQLite path is not UTF-8"))?,
        )
        .map_err(error)?;
        let mut connection = Self {
            api,
            handle: ptr::null_mut(),
            trace,
        };
        // Existing database, normal compile-time mutex policy; no CREATE or
        // weakened locking. Connection/statement stay on this one caller thread.
        let code =
            unsafe { (connection.api.open)(path.as_ptr(), &mut connection.handle, 2, ptr::null()) };
        if trace {
            eprintln!("sqlite: open returned {code}");
        }
        connection.check(code)?;
        Ok(connection)
    }
    fn check(&self, code: c_int) -> io::Result<()> {
        if code == 0 {
            return Ok(());
        }
        if self.handle.is_null() {
            return Err(error(format!("SQLite open failed: {code}")));
        }
        let message = unsafe { CStr::from_ptr((self.api.message)(self.handle)) }.to_string_lossy();
        Err(error(format!("SQLite {code}: {message}")))
    }
    pub fn exec(&self, sql: &str) -> io::Result<()> {
        if self.trace {
            eprintln!("sqlite: exec settings");
        }
        let text = CString::new(sql).map_err(error)?;
        self.check(unsafe {
            (self.api.exec)(
                self.handle,
                text.as_ptr(),
                None,
                ptr::null_mut(),
                ptr::null_mut(),
            )
        })
    }
    pub fn version(&self) -> String {
        unsafe { CStr::from_ptr((self.api.version)()) }
            .to_string_lossy()
            .into_owned()
    }
    pub fn prepare<'a>(&'a self, sql: &str) -> io::Result<Statement<'a>> {
        if self.trace {
            eprintln!("sqlite: prepare");
        }
        let text = CString::new(sql).map_err(error)?;
        let mut result = Statement {
            connection: self,
            handle: ptr::null_mut(),
        };
        self.check(unsafe {
            (self.api.prepare)(
                self.handle,
                text.as_ptr(),
                -1,
                &mut result.handle,
                ptr::null_mut(),
            )
        })?;
        if result.handle.is_null() {
            return Err(error("missing SQLite statement"));
        }
        Ok(result)
    }
}
impl Drop for Connection {
    fn drop(&mut self) {
        if self.trace {
            eprintln!("sqlite: closing database");
        }
        if !self.handle.is_null() {
            unsafe { (self.api.close)(self.handle) };
        }
        if self.trace {
            eprintln!("sqlite: shutting down");
        }
        unsafe { (self.api.shutdown)() };
        if self.trace {
            eprintln!("sqlite: shutdown complete");
        }
    }
}
pub struct Statement<'a> {
    connection: &'a Connection,
    handle: Handle,
}
impl Statement<'_> {
    fn column_json(&self, index: c_int) -> io::Result<Value> {
        let db = self.connection;
        let pointer = unsafe { (db.api.text)(self.handle, index) };
        let length = unsafe { (db.api.bytes)(self.handle, index) };
        if pointer.is_null() || length < 0 || length as usize > 4 * 1024 * 1024 {
            return Err(error("invalid or oversized SQLite JSON result"));
        }
        serde_json::from_slice(unsafe { std::slice::from_raw_parts(pointer, length as usize) })
            .map_err(error)
    }
    fn column_string(&self, index: c_int) -> io::Result<String> {
        let db = self.connection;
        let pointer = unsafe { (db.api.text)(self.handle, index) };
        let length = unsafe { (db.api.bytes)(self.handle, index) };
        if pointer.is_null() || !(0..=128).contains(&length) {
            return Err(error("invalid SQLite block label"));
        }
        std::str::from_utf8(unsafe { std::slice::from_raw_parts(pointer, length as usize) })
            .map(str::to_owned)
            .map_err(error)
    }
    fn next(&mut self) -> io::Result<bool> {
        match unsafe { (self.connection.api.step)(self.handle) } {
            100 => Ok(true),
            101 => Ok(false),
            code => {
                self.connection.check(code)?;
                Err(error("unexpected SQLite step result"))
            }
        }
    }
    fn with_parameters<T>(
        &mut self,
        parameters: &[&str],
        read: impl FnOnce(&mut Self) -> io::Result<T>,
    ) -> io::Result<T> {
        let db = self.connection;
        if db.trace {
            eprintln!("sqlite: query binding");
        }
        let result = (|| {
            for (i, parameter) in parameters.iter().enumerate() {
                let size = c_int::try_from(parameter.len()).map_err(error)?;
                // SQLITE_STATIC is safe: borrowed UTF-8 parameter bytes stay
                // alive until reset+clear below, including every error path.
                db.check(unsafe {
                    (db.api.bind)(
                        self.handle,
                        (i + 1) as c_int,
                        parameter.as_ptr().cast(),
                        size,
                        None,
                    )
                })?;
            }
            read(self)
        })();
        let reset = unsafe { (db.api.reset)(self.handle) };
        let clear = unsafe { (db.api.clear)(self.handle) };
        result.and_then(|value| {
            db.check(reset)?;
            db.check(clear)?;
            Ok(value)
        })
    }
    pub fn query(&mut self, parameters: &[&str]) -> io::Result<Value> {
        if unsafe { (self.connection.api.columns)(self.handle) } != 1 {
            return Err(error("expected one JSON result column"));
        }
        self.with_parameters(parameters, |statement| {
            if !statement.next()? {
                return Err(error("missing SQLite metadata row"));
            }
            let value = statement.column_json(0)?;
            if statement.next()? {
                return Err(error("unexpected additional metadata row"));
            }
            Ok(value)
        })
    }
    pub fn blocks(
        &mut self,
        parameters: &[&str],
        names: impl Iterator<Item = String>,
    ) -> io::Result<Value> {
        if unsafe { (self.connection.api.columns)(self.handle) } != 3 {
            return Err(error("expected block/ordinal/JSON rowset"));
        }
        let mut result: serde_json::Map<_, _> =
            names.map(|name| (name, Value::Array(Vec::new()))).collect();
        self.with_parameters(parameters, |statement| {
            while statement.next()? {
                let block = statement.column_string(0)?;
                let row = statement.column_json(2)?;
                let target = result
                    .get_mut(&block)
                    .and_then(Value::as_array_mut)
                    .ok_or_else(|| error("unknown SQL result block"))?;
                if target.len() >= 1000 {
                    return Err(error("SQL result exceeds requested block bound"));
                }
                target.push(row);
            }
            Ok(Value::Object(result))
        })
    }
}
impl Drop for Statement<'_> {
    fn drop(&mut self) {
        if !self.handle.is_null() {
            unsafe { (self.connection.api.finalize)(self.handle) };
        }
    }
}
