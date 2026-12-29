use std::collections::{HashMap, HashSet, VecDeque};
use std::path::PathBuf;
use std::ptr;
use std::sync::mpsc::{self, Sender};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use windows_sys::Win32::Networking::WinHttp::{
    WinHttpCloseHandle, WinHttpConnect, WinHttpOpen, WinHttpOpenRequest, WinHttpQueryDataAvailable,
    WinHttpQueryHeaders, WinHttpReadData, WinHttpReceiveResponse, WinHttpSendRequest,
    WinHttpSetTimeouts, WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY, WINHTTP_FLAG_SECURE,
    WINHTTP_QUERY_FLAG_NUMBER, WINHTTP_QUERY_STATUS_CODE,
};

use crate::win32_util::{atomic_write_string, base64_encode, to_wide};

const MAX_LRU_ENTRIES: usize = 128;
const FAILED_RETRY_COOLDOWN: Duration = Duration::from_secs(300);

struct CacheInner {
    lru_order: VecDeque<String>,
    entries: HashMap<String, String>,
    pending: HashSet<String>,
    failed_until: HashMap<String, Instant>,
    char_ids: HashMap<String, u64>,
    cache_dir: PathBuf,
}

impl CacheInner {
    fn insert_lru(&mut self, key: String, data_url: String) {
        if self.entries.contains_key(&key) {
            self.lru_order.retain(|k| k != &key);
        } else if self.entries.len() >= MAX_LRU_ENTRIES {
            if let Some(oldest) = self.lru_order.pop_front() {
                self.entries.remove(&oldest);
            }
        }
        self.lru_order.push_back(key.clone());
        self.entries.insert(key, data_url);
    }

    fn get_lru(&mut self, key: &str) -> Option<String> {
        if let Some(val) = self.entries.get(key).cloned() {
            self.lru_order.retain(|k| k != key);
            self.lru_order.push_back(key.to_string());
            Some(val)
        } else {
            None
        }
    }
}

/// Bounded 128-entry LRU + disk portrait cache backed by WinHTTP (`esi.evetech.net` & `images.evetech.net`).
pub struct PortraitCache {
    inner: Arc<Mutex<CacheInner>>,
    tx: Sender<String>,
}

impl PortraitCache {
    pub fn new(base_dir: PathBuf) -> Self {
        let cache_dir = base_dir.join("Cache").join("Portraits");
        let _ = std::fs::create_dir_all(&cache_dir);

        let mut char_ids = HashMap::new();
        let id_map_path = cache_dir.join("character_ids.json");
        if let Ok(text) = std::fs::read_to_string(&id_map_path) {
            if let Ok(map) = serde_json::from_str::<HashMap<String, u64>>(&text) {
                char_ids = map;
            }
        }

        let inner = Arc::new(Mutex::new(CacheInner {
            lru_order: VecDeque::with_capacity(MAX_LRU_ENTRIES),
            entries: HashMap::new(),
            pending: HashSet::new(),
            failed_until: HashMap::new(),
            char_ids,
            cache_dir: cache_dir.clone(),
        }));

        let (tx, rx) = mpsc::channel::<String>();
        let worker_inner = Arc::clone(&inner);
        let _ = thread::Builder::new()
            .name("portrait-fetcher".into())
            .spawn(move || {
                while let Ok(char_name) = rx.recv() {
                    let result = fetch_or_load_portrait(&worker_inner, &char_name);
                    if let Ok(mut guard) = worker_inner.lock() {
                        guard.pending.remove(&char_name);
                        match result {
                            Some(data_url) => {
                                guard.failed_until.remove(&char_name);
                                guard.insert_lru(char_name, data_url);
                            }
                            None => {
                                guard.failed_until.insert(char_name, Instant::now() + FAILED_RETRY_COOLDOWN);
                            }
                        }
                    }
                }
            });

        Self { inner, tx }
    }

    /// Non-blocking lookup: returns `Some("data:image/jpeg;base64,...")` if cached,
    /// otherwise enqueues an async WinHTTP fetch and returns `None`.
    pub fn get_or_request(&self, character_name: &str) -> Option<String> {
        let name = character_name.trim();
        if name.is_empty() {
            return None;
        }
        let mut guard = self.inner.lock().ok()?;
        if let Some(url) = guard.get_lru(name) {
            return Some(url);
        }
        // Check disk cache synchronously if tiny JPEG exists
        let file = disk_path(&guard.cache_dir, name);
        if file.is_file() {
            if let Ok(bytes) = std::fs::read(&file) {
                if !bytes.is_empty() {
                    let data_url = format!("data:image/jpeg;base64,{}", base64_encode(&bytes));
                    guard.insert_lru(name.to_string(), data_url.clone());
                    return Some(data_url);
                }
            }
        }
        let in_cooldown = guard
            .failed_until
            .get(name)
            .map(|&until| Instant::now() < until)
            .unwrap_or(false);
        if !guard.pending.contains(name) && !in_cooldown {
            guard.pending.insert(name.to_string());
            let _ = self.tx.send(name.to_string());
        }
        None
    }
}

fn disk_path(cache_dir: &PathBuf, name: &str) -> PathBuf {
    let safe: String = name
        .chars()
        .map(|c| if c.is_alphanumeric() || c == '-' || c == '_' || c == ' ' { c } else { '_' })
        .collect();
    let trimmed = safe.trim().trim_end_matches('.');
    let stem = if trimmed.is_empty() { "unknown_pilot" } else { trimmed };
    cache_dir.join(format!("p_{}.jpg", stem))
}

fn fetch_or_load_portrait(inner: &Arc<Mutex<CacheInner>>, char_name: &str) -> Option<String> {
    let (cache_dir, cached_id) = {
        let g = inner.lock().ok()?;
        (g.cache_dir.clone(), g.char_ids.get(char_name).copied())
    };
    let file = disk_path(&cache_dir, char_name);
    if let Ok(bytes) = std::fs::read(&file) {
        if !bytes.is_empty() {
            return Some(format!("data:image/jpeg;base64,{}", base64_encode(&bytes)));
        }
    }

    let char_id = match cached_id {
        Some(id) => id,
        None => {
            let id = resolve_character_id_esi(char_name)?;
            if let Ok(mut g) = inner.lock() {
                g.char_ids.insert(char_name.to_string(), id);
                if let Ok(json) = serde_json::to_string(&g.char_ids) {
                    let _ = atomic_write_string(&cache_dir.join("character_ids.json"), &json);
                }
            }
            id
        }
    };

    let path = format!("/characters/{}/portrait?size=128", char_id);
    let bytes = winhttp_request("images.evetech.net", "GET", &path, None)?;
    if bytes.len() < 100 {
        return None;
    }
    let _ = std::fs::write(&file, &bytes);
    Some(format!("data:image/jpeg;base64,{}", base64_encode(&bytes)))
}

fn resolve_character_id_esi(char_name: &str) -> Option<u64> {
    let body = serde_json::to_string(&[char_name]).ok()?;
    let resp = winhttp_request("esi.evetech.net", "POST", "/latest/universe/ids/", Some(body.as_bytes()))?;
    let val: serde_json::Value = serde_json::from_slice(&resp).ok()?;
    val.get("characters")?
        .as_array()?
        .first()?
        .get("id")?
        .as_u64()
}

/// Pure WinHTTP HTTPS GET/POST helper (zero OpenSSL / reqwest dependency).
fn winhttp_request(host: &str, method: &str, path: &str, body: Option<&[u8]>) -> Option<Vec<u8>> {
    unsafe {
        let ua = to_wide("EVE-O-Next/2.0");
        let h_session = WinHttpOpen(
            ua.as_ptr(),
            WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY,
            ptr::null(),
            ptr::null(),
            0,
        );
        if h_session.is_null() {
            return None;
        }
        WinHttpSetTimeouts(h_session, 4000, 4000, 5000, 5000);

        let w_host = to_wide(host);
        let h_connect = WinHttpConnect(h_session, w_host.as_ptr(), 443, 0);
        if h_connect.is_null() {
            WinHttpCloseHandle(h_session);
            return None;
        }

        let w_method = to_wide(method);
        let w_path = to_wide(path);
        let h_req = WinHttpOpenRequest(
            h_connect,
            w_method.as_ptr(),
            w_path.as_ptr(),
            ptr::null(),
            ptr::null(),
            ptr::null_mut(),
            WINHTTP_FLAG_SECURE,
        );
        if h_req.is_null() {
            WinHttpCloseHandle(h_connect);
            WinHttpCloseHandle(h_session);
            return None;
        }

        let headers = if body.is_some() {
            Some(to_wide("Content-Type: application/json\r\nAccept: application/json\r\n"))
        } else {
            None
        };
        let (hdr_ptr, hdr_len) = match &headers {
            Some(h) => (h.as_ptr(), (h.len() - 1) as u32),
            None => (ptr::null(), 0),
        };
        let (body_ptr, body_len) = match body {
            Some(b) => (b.as_ptr() as *mut core::ffi::c_void, b.len() as u32),
            None => (ptr::null_mut(), 0),
        };

        let sent = WinHttpSendRequest(h_req, hdr_ptr, hdr_len, body_ptr, body_len, body_len, 0);
        let result = if sent != 0 && WinHttpReceiveResponse(h_req, ptr::null_mut()) != 0 {
            let mut status: u32 = 0;
            let mut status_len = std::mem::size_of::<u32>() as u32;
            let _ = WinHttpQueryHeaders(
                h_req,
                WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER,
                ptr::null(),
                &mut status as *mut u32 as *mut _,
                &mut status_len,
                ptr::null_mut(),
            );
            if (200..300).contains(&status) {
                let mut out = Vec::with_capacity(8192);
                loop {
                    let mut avail: u32 = 0;
                    if WinHttpQueryDataAvailable(h_req, &mut avail) == 0 || avail == 0 {
                        break;
                    }
                    let mut chunk = vec![0u8; avail as usize];
                    let mut read: u32 = 0;
                    if WinHttpReadData(h_req, chunk.as_mut_ptr() as *mut _, avail, &mut read) == 0 || read == 0 {
                        break;
                    }
                    out.extend_from_slice(&chunk[..read as usize]);
                    if out.len() > 512 * 1024 {
                        break;
                    }
                }
                Some(out)
            } else {
                None
            }
        } else {
            None
        };

        WinHttpCloseHandle(h_req);
        WinHttpCloseHandle(h_connect);
        WinHttpCloseHandle(h_session);
        result
    }
}
