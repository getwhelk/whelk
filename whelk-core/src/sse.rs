#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ServerSentEvent {
    pub event: Option<String>,
    pub data: String,
    pub last_event_id: Option<String>,
    pub retry: Option<i64>,
}

const BOM: [u8; 3] = [0xEF, 0xBB, 0xBF];

fn parse_retry(value: &str) -> Option<i64> {
    if value.is_empty() || !value.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    value.parse().ok()
}

pub const MAX_FRAME_BYTES: usize = 8 * 1024 * 1024;

#[derive(Debug)]
pub struct SseParser {
    buffer: Vec<u8>,
    data_lines: Vec<String>,
    event_type: Option<String>,
    last_event_id: Option<String>,
    retry: Option<i64>,
    at_stream_start: bool,
    pending_data_bytes: usize,
    overflowed: bool,
}

impl Default for SseParser {
    fn default() -> Self {
        Self::new()
    }
}

impl SseParser {
    pub fn new() -> Self {
        SseParser {
            buffer: Vec::new(),
            data_lines: Vec::new(),
            event_type: None,
            last_event_id: None,
            retry: None,
            at_stream_start: true,
            pending_data_bytes: 0,
            overflowed: false,
        }
    }

    pub fn overflowed(&self) -> bool {
        self.overflowed
    }

    pub fn feed(&mut self, bytes: &[u8]) -> Vec<ServerSentEvent> {
        if self.overflowed {
            return Vec::new();
        }
        if self.held().saturating_add(bytes.len()) > MAX_FRAME_BYTES {
            self.latch_overflow();
            return Vec::new();
        }
        self.buffer.extend_from_slice(bytes);

        if self.at_stream_start {
            if self.buffer.len() < BOM.len() && BOM.starts_with(self.buffer.as_slice()) {
                return Vec::new();
            }
            if self.buffer.starts_with(&BOM) {
                self.buffer.drain(..BOM.len());
            }
            self.at_stream_start = false;
        }

        let mut events = Vec::new();
        while let Some(line) = self.next_line(false) {
            if let Some(event) = self.process(&line) {
                events.push(event);
            }
            if self.held() > MAX_FRAME_BYTES {
                self.latch_overflow();
                return events;
            }
        }
        events
    }

    fn held(&self) -> usize {
        self.buffer.len().saturating_add(self.pending_data_bytes)
    }

    fn latch_overflow(&mut self) {
        self.overflowed = true;
        self.buffer.clear();
        self.data_lines.clear();
        self.pending_data_bytes = 0;
    }

    pub fn finish(&mut self) -> Vec<ServerSentEvent> {
        let mut events = Vec::new();
        while let Some(line) = self.next_line(true) {
            if let Some(event) = self.process(&line) {
                events.push(event);
            }
        }
        self.buffer.clear();
        self.data_lines.clear();
        self.pending_data_bytes = 0;
        self.event_type = None;
        events
    }

    fn next_line(&mut self, is_eof: bool) -> Option<String> {
        let mut index = 0;
        while index < self.buffer.len() {
            let byte = self.buffer[index];
            if byte == 0x0A {
                let line = String::from_utf8_lossy(&self.buffer[..index]).into_owned();
                self.buffer.drain(..index + 1);
                return Some(line);
            }
            if byte == 0x0D {
                if index + 1 == self.buffer.len() && !is_eof {
                    return None;
                }
                if index + 1 == self.buffer.len() {
                    let line = String::from_utf8_lossy(&self.buffer[..index]).into_owned();
                    self.buffer.clear();
                    return Some(line);
                }
                let line = String::from_utf8_lossy(&self.buffer[..index]).into_owned();
                let advance = if self.buffer[index + 1] == 0x0A {
                    index + 2
                } else {
                    index + 1
                };
                self.buffer.drain(..advance);
                return Some(line);
            }
            index += 1;
        }
        None
    }

    fn process(&mut self, line: &str) -> Option<ServerSentEvent> {
        if line.is_empty() {
            return self.dispatch();
        }
        if line.starts_with(':') {
            return None;
        }

        let (name, value) = match line.find(':') {
            Some(colon) => {
                let name = &line[..colon];
                let value = &line[colon + 1..];
                (name, value.strip_prefix(' ').unwrap_or(value))
            }
            None => (line, ""),
        };

        match name {
            "event" => self.event_type = Some(value.to_string()),
            "data" => {
                self.data_lines.push(value.to_string());
                self.pending_data_bytes = self.pending_data_bytes.saturating_add(value.len());
            }
            "id" => {
                if !value.contains('\0') {
                    self.last_event_id = Some(value.to_string());
                }
            }
            "retry" => self.retry = parse_retry(value).or(self.retry),
            _ => {}
        }
        None
    }

    fn dispatch(&mut self) -> Option<ServerSentEvent> {
        let result = if self.data_lines.is_empty() {
            None
        } else {
            Some(ServerSentEvent {
                event: self.event_type.clone(),
                data: self.data_lines.join("\n"),
                last_event_id: self.last_event_id.clone(),
                retry: self.retry,
            })
        };
        self.data_lines.clear();
        self.pending_data_bytes = 0;
        self.event_type = None;
        result
    }
}
