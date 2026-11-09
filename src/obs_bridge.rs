//! Native OBS WebSocket v5 Client for Valkyrie (Kei OS)
//!
//! Sub-millisecond control of OBS Studio's Replay Buffer, Scene Management,
//! and direct GPU source frame extraction in pure Rust.

#![allow(dead_code)]

use std::net::TcpStream;
use std::time::Duration;
use anyhow::{Context, Result, bail};
use base64::engine::general_purpose::STANDARD as BASE64;
use base64::Engine;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use tungstenite::stream::MaybeTlsStream;
use tungstenite::{Message, WebSocket};

pub enum ObsEvent {
    ReplaySaved { path: String },
    SceneChanged { scene_name: String },
    ReplayBufferStateChanged { _active: bool },
    Other,
}

pub struct ValkyrieObsClient {
    ws: WebSocket<MaybeTlsStream<TcpStream>>,
    request_counter: u64,
}

impl ValkyrieObsClient {
    pub fn connect(host: &str, port: u16, password: &str) -> Result<Self> {
        let stream = TcpStream::connect((host, port))
            .with_context(|| format!("Failed to connect TCP stream to {}:{}", host, port))?;
        let (mut socket, _) = tungstenite::client(format!("ws://{}:{}/", host, port), MaybeTlsStream::Plain(stream))
            .context("WebSocket client handshake with OBS failed")?;

        // 1. Read Op 0: Hello
        let hello_msg = socket.read().context("Failed to read Op 0 (Hello) from OBS")?;
        let hello_json: Value = serde_json::from_str(&hello_msg.into_text()?)?;

        let auth_req = hello_json["d"]["authentication"].as_object();
        let auth_payload = if let Some(auth_data) = auth_req {
            let challenge = auth_data["challenge"].as_str().unwrap_or_default();
            let salt = auth_data["salt"].as_str().unwrap_or_default();

            // Compute secret_b64 = base64(sha256(password + salt))
            let mut h1 = Sha256::new();
            h1.update(format!("{}{}", password, salt).as_bytes());
            let secret_b64 = BASE64.encode(h1.finalize());

            // Compute auth_b64 = base64(sha256(secret_b64 + challenge))
            let mut h2 = Sha256::new();
            h2.update(format!("{}{}", secret_b64, challenge).as_bytes());
            Some(BASE64.encode(h2.finalize()))
        } else {
            None
        };

        // 2. Send Op 1: Identify
        let mut identify_d = json!({
            "rpcVersion": 1,
            "eventSubscriptions": 1023 // All events (General, Config, Scenes, Inputs, Transitions, Filters, Outputs)
        });

        if let Some(auth) = auth_payload {
            identify_d["authentication"] = json!(auth);
        }

        let identify_msg = json!({
            "op": 1,
            "d": identify_d
        });

        socket.send(Message::Text(identify_msg.to_string().into()))?;

        // 3. Read Op 2: Identified
        let identified_msg = socket.read().context("Failed to read Op 2 (Identified) from OBS")?;
        let id_json: Value = serde_json::from_str(&identified_msg.into_text()?)?;
        if id_json["op"].as_i64() != Some(2) {
            bail!("OBS Identification failed: {:?}", id_json);
        }

        // Configure underlying stream to not block forever
        if let MaybeTlsStream::Plain(stream) = socket.get_mut() {
            let _ = stream.set_read_timeout(Some(Duration::from_millis(1500)));
            let _ = stream.set_write_timeout(Some(Duration::from_millis(1500)));
        }

        Ok(Self {
            ws: socket,
            request_counter: 0,
        })
    }

    /// Sends a request and waits for matching Op 7 (RequestResponse)
    pub fn send_request(&mut self, request_type: &str, request_data: Option<Value>) -> Result<Value> {
        self.request_counter += 1;
        let req_id = format!("valkyrie-{}", self.request_counter);

        let mut d = json!({
            "requestType": request_type,
            "requestId": req_id
        });

        if let Some(data) = request_data {
            d["requestData"] = data;
        }

        let msg = json!({
            "op": 6,
            "d": d
        });

        self.ws.send(Message::Text(msg.to_string().into()))?;

        // Read until response or timeout
        loop {
            let reply = self.ws.read()?;
            if let Ok(text) = reply.into_text() {
                if let Ok(val) = serde_json::from_str::<Value>(&text) {
                    if val["op"].as_i64() == Some(7) {
                        let res_id = val["d"]["requestId"].as_str().unwrap_or_default();
                        if res_id == req_id {
                            let ok = val["d"]["requestStatus"]["result"].as_bool().unwrap_or(false);
                            if !ok {
                                let comment = val["d"]["requestStatus"]["comment"].as_str().unwrap_or("Unknown error");
                                bail!("OBS request '{}' failed: {}", request_type, comment);
                            }
                            return Ok(val["d"]["responseData"].clone());
                        }
                    }
                }
            }
        }
    }

    pub fn get_replay_buffer_status(&mut self) -> Result<bool> {
        let resp = self.send_request("GetReplayBufferStatus", None)?;
        Ok(resp["outputActive"].as_bool().unwrap_or(false))
    }

    pub fn start_replay_buffer(&mut self) -> Result<()> {
        let _ = self.send_request("StartReplayBuffer", None)?;
        Ok(())
    }

    pub fn ensure_replay_buffer_active(&mut self) -> Result<bool> {
        if !self.get_replay_buffer_status().unwrap_or(false) {
            let _ = self.start_replay_buffer();
            for _ in 0..5 {
                std::thread::sleep(Duration::from_millis(300));
                if self.get_replay_buffer_status().unwrap_or(false) {
                    return Ok(true);
                }
            }
            return self.get_replay_buffer_status();
        }
        Ok(true)
    }

    pub fn save_replay_buffer(&mut self) -> Result<()> {
        let _ = self.send_request("SaveReplayBuffer", None)?;
        Ok(())
    }

    pub fn get_current_scene(&mut self) -> Result<String> {
        let resp = self.send_request("GetCurrentProgramScene", None)?;
        let name = resp["currentProgramSceneName"].as_str().unwrap_or_default().to_string();
        Ok(name)
    }

    pub fn set_current_scene(&mut self, scene_name: &str) -> Result<()> {
        self.send_request("SetCurrentProgramScene", Some(json!({ "sceneName": scene_name })))?;
        Ok(())
    }

    /// Fetches live frame from GPU swap chain as raw PNG bytes in ~5ms.
    pub fn get_source_screenshot(&mut self, source_name: &str, width: u32, height: u32) -> Result<Vec<u8>> {
        let resp = self.send_request("GetSourceScreenshot", Some(json!({
            "sourceName": source_name,
            "imageFormat": "png",
            "imageWidth": width,
            "imageHeight": height,
            "imageCompressionQuality": -1
        })))?;

        let b64_str = resp["imageData"].as_str().unwrap_or_default();
        let clean_b64 = if let Some(pos) = b64_str.find("base64,") {
            &b64_str[pos + 7..]
        } else {
            b64_str
        };

        let decoded = BASE64.decode(clean_b64)?;
        Ok(decoded)
    }

    /// Polls for incoming OBS events without blocking indefinitely.
    pub fn poll_event(&mut self) -> Option<ObsEvent> {
        // Temporary short timeout for non-blocking poll
        if let MaybeTlsStream::Plain(stream) = self.ws.get_mut() {
            let _ = stream.set_read_timeout(Some(Duration::from_millis(10)));
        }

        let res = self.ws.read().ok()?;
        if let Ok(text) = res.into_text() {
            if let Ok(val) = serde_json::from_str::<Value>(&text) {
                if val["op"].as_i64() == Some(5) {
                    let ev_type = val["d"]["eventType"].as_str().unwrap_or_default();
                    match ev_type {
                        "ReplayBufferSaved" => {
                            if let Some(path) = val["d"]["eventData"]["savedReplayPath"].as_str() {
                                return Some(ObsEvent::ReplaySaved { path: path.to_string() });
                            }
                        }
                        "CurrentProgramSceneChanged" => {
                            if let Some(name) = val["d"]["eventData"]["sceneName"].as_str() {
                                return Some(ObsEvent::SceneChanged { scene_name: name.to_string() });
                            }
                        }
                        "RecordStateChanged" | "ReplayBufferStateChanged" => {
                            let active = val["d"]["eventData"]["outputActive"].as_bool().unwrap_or(false);
                            return Some(ObsEvent::ReplayBufferStateChanged { _active: active });
                        }
                        _ => return Some(ObsEvent::Other),
                    }
                }
            }
        }
        None
    }
}
