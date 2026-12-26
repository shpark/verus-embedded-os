//! A USB serial port (CDC ACM) on the USB controller of the RP2350, as a console.
//!
//! Everything happens in `poll`; the controller raises no interrupt. It answers the
//! host with "not yet" (NAK) by itself until we hand it a buffer, so a poll that
//! comes late costs time but no data. Output waits in a ring buffer until the host
//! has confirmed it. The controller cannot access any memory but its own.
//!
//! The hardware is behind a trait, so that `tests/usb` can run all of this on a PC
//! against a model of the controller. Register names are those of the datasheet,
//! section 12.7.

pub trait Hardware {
    /// Access a word, by its offset from the start of the controller's memory.
    fn read(&mut self, offset: usize) -> u32;
    fn write(&mut self, offset: usize, value: u32);
    /// Let at least one cycle of the controller's 48 MHz clock pass.
    fn settle(&mut self);
    /// Microseconds. Wraps around.
    fn micros(&mut self) -> u32;
    /// Raise the interrupt that tells the application about received bytes.
    fn pend(&mut self);
}

/// VID and PID that pid.codes reserves for private tests. They are not unique, and
/// must not be used on a device that is given to others.
const VENDOR: u16 = 0x1209;
const PRODUCT: u16 = 0x0001;
/// scripts/board_pico2.py looks for this name.
const NAME: &str = "verus-kernel console";

/// Bytes of output that can wait. A power of two.
pub const BUFFER: usize = 4096;
/// The largest packet, and the size of each buffer in the controller's memory.
const PACKET: usize = 64;

/// How long the host may leave a packet waiting before we drop output.
const PATIENCE: u32 = 500_000;
/// Opening a port on Linux tells us at once, but until the program has set up the
/// terminal, the driver echoes what we send. So wait a little.
const OPENING: u32 = 50_000;
/// How long the program on the host may take to read what its driver has received.
/// It would lose that when we disconnect.
const CLOSING: u32 = 200_000;
/// Stands in the output where some is missing.
const LOST: &[u8] = b"\n[output lost]\n";

/// Endpoints are numbered as the bits of BUFF_STATUS: twice the number in USB, plus
/// one if data comes from the host.
const CONTROL_IN: usize = 0;
const CONTROL_OUT: usize = 1;
/// Part of the standard, but we never send anything on it.
const NOTIFY_IN: usize = 2;
const DATA_IN: usize = 4;
const DATA_OUT: usize = 5;

// The controller's memory. Bits can only be set and cleared by writing whole words.
const SETUP_PACKET: usize = 0;
/// One word for each endpoint but the control endpoint. That one is always enabled.
const ENDPOINT_CONTROL: usize = 0;
const ENABLE: u32 = 1 << 31;
/// Report each packet in BUFF_STATUS.
const EACH_PACKET: u32 = 1 << 29;
const BULK: u32 = 2 << 26;
const INTERRUPT: u32 = 3 << 26;
/// One word for each endpoint, with the length in the lowest bits.
const BUFFER_CONTROL: usize = 0x80;
const FULL: u32 = 1 << 15;
const DATA1: u32 = 1 << 13;
const STALL: u32 = 1 << 11;
/// The buffer belongs to the controller, until it clears this bit.
const AVAILABLE: u32 = 1 << 10;
const LENGTH: u32 = 0x3ff;
const CONTROL_BUFFER: usize = 0x100;
const NOTIFY_BUFFER: usize = 0x180;
const DATA_IN_BUFFER: usize = 0x1c0;
const DATA_OUT_BUFFER: usize = 0x200;
const MEMORY_END: usize = 0x1000;

const REGISTERS: usize = 0x1_0000;
/// Aliases that set or clear the bits written to them. Not for the memory. Status
/// bits are cleared through the second, too.
const SET: usize = 0x2000;
const CLEAR: usize = 0x3000;
const ADDR_ENDP: usize = REGISTERS;
const MAIN_CTRL: usize = REGISTERS + 0x40;
/// The rest is 0: device, not host, and no isolation of the PHY.
const CONTROLLER_EN: u32 = 1;
const SIE_CTRL: usize = REGISTERS + 0x4c;
/// `EACH_PACKET` for the control endpoint.
const EP0_INT_1BUF: u32 = 1 << 29;
/// Tells the host that a device is there.
const PULLUP_EN: u32 = 1 << 16;
const SIE_STATUS: usize = REGISTERS + 0x50;
const BUS_RESET: u32 = 1 << 19;
const SETUP_REC: u32 = 1 << 17;
const BUFF_STATUS: usize = REGISTERS + 0x58;
const EP_ABORT: usize = REGISTERS + 0x60;
const EP_ABORT_DONE: usize = REGISTERS + 0x64;
const EP_STALL_ARM: usize = REGISTERS + 0x68;
const USB_MUXING: usize = REGISTERS + 0x74;
const TO_PHY_SOFTCON: u32 = 1 | 1 << 3;
const USB_PWR: usize = REGISTERS + 0x78;
/// The board does not tell us whether there is power on the USB port. Say yes.
const VBUS_DETECT_OVERRIDE: u32 = 1 << 2 | 1 << 3;

const fn low(value: u16) -> u8 {
    value as u8
}
const fn high(value: u16) -> u8 {
    (value >> 8) as u8
}

#[rustfmt::skip]
const DEVICE: [u8; 18] = [
    18, 1, 0x10, 0x01,              // USB 1.1: from 2.0 on, hosts ask for more
    2, 0, 0, PACKET as u8,          // communications device
    low(VENDOR), high(VENDOR), low(PRODUCT), high(PRODUCT),
    0x00, 0x01, 0, 1, 0, 1,         // only the product has a name; one configuration
];

#[rustfmt::skip]
const CONFIGURATION: [u8; 67] = [
    9, 2, 67, 0, 2, 1, 0, 0x80, 50, // two interfaces, powered by the bus, 100 mA
    // Protocol 0: does not claim to be a modem, which some programs would talk to.
    9, 4, 0, 0, 1, 2, 2, 0, 0,      // interface 0: control of a serial port
    5, 0x24, 0, 0x10, 0x01,         // CDC 1.1
    5, 0x24, 1, 0, 1,               // no call management
    4, 0x24, 2, 2,                  // has the line coding and control line requests
    5, 0x24, 6, 0, 1,               // interface 0 controls interface 1
    7, 5, 0x81, 3, 8, 0, 16,        // notifications
    9, 4, 1, 0, 2, 10, 0, 0, 0,     // interface 1: data
    7, 5, 0x82, 2, PACKET as u8, 0, 0,
    7, 5, 0x02, 2, PACKET as u8, 0, 0,
];

/// What the control endpoint does next.
#[derive(Clone, Copy, PartialEq)]
enum Stage {
    Idle,
    /// Sending `reply`, then the host confirms.
    Reply,
    Confirmation,
    /// Receiving the line coding, then we confirm.
    LineCoding,
    Confirming,
}

pub struct Console<H> {
    pub hw: H,
    /// In `poll`. If that faults, the report must not enter it again.
    busy: bool,
    /// Bit n: the controller has the buffer of endpoint n.
    armed: u32,

    stage: Stage,
    reply: [u8; 128],
    reply_len: usize,
    reply_sent: usize,
    /// As many bytes as the host asked for: the reply needs no short packet to end it.
    reply_exact: bool,
    /// Takes effect once we have confirmed it.
    new_address: Option<u8>,
    line_coding: [u8; 7],

    /// The host has reset the bus, so there is one.
    host: bool,
    configured: bool,
    /// A program on the host has opened the port (DTR), and since when.
    open: bool,
    opened: u32,
    /// `OPENING` has passed since then.
    ready: bool,

    /// Output from `tail` to `head`, which count bytes and wrap around.
    output: &'static mut [u8; BUFFER],
    head: usize,
    tail: usize,
    /// How much of it is in the controller. It stays here until the host has it.
    sending: usize,
    /// The next packet will be a DATA1.
    output_odd: bool,
    /// The last packet was full. Without another, the host waits for more.
    unfinished: bool,
    /// When the host last took a packet, or could have.
    progress: u32,
    /// The host has not taken a packet for `PATIENCE`.
    stuck: bool,
    lost: bool,

    input: [u8; PACKET],
    input_len: usize,
    input_next: usize,
    /// A packet of this length waits in the controller's memory.
    input_waiting: Option<usize>,
    input_odd: bool,
    listening: bool,
    /// The host has set 1200 baud, a common way to ask for a restart into the boot ROM.
    pub restart: bool,
}

/// Copy `len` bytes into the controller's memory.
fn fill<H: Hardware>(hw: &mut H, buffer: usize, len: usize, byte: impl Fn(usize) -> u8) {
    for start in (0..len).step_by(4) {
        let word = [0, 1, 2, 3].map(|i| if start + i < len { byte(start + i) } else { 0 });
        hw.write(buffer + start, u32::from_le_bytes(word));
    }
}

fn take<H: Hardware>(hw: &mut H, buffer: usize, bytes: &mut [u8]) {
    for (i, word) in bytes.chunks_mut(4).enumerate() {
        word.copy_from_slice(&hw.read(buffer + 4 * i).to_le_bytes()[..word.len()]);
    }
}

impl<H: Hardware> Console<H> {
    /// Start the controller, which has just left reset, and connect to the host.
    pub fn new(mut hw: H, output: &'static mut [u8; BUFFER]) -> Self {
        for offset in (0..MEMORY_END).step_by(4) {
            hw.write(offset, 0);
        }
        hw.write(USB_MUXING, TO_PHY_SOFTCON);
        hw.write(USB_PWR, VBUS_DETECT_OVERRIDE);
        hw.write(MAIN_CTRL, CONTROLLER_EN);
        hw.write(SIE_CTRL, EP0_INT_1BUF);
        hw.write(SIE_CTRL + SET, PULLUP_EN);
        Console {
            hw,
            busy: false,
            armed: 0,
            stage: Stage::Idle,
            reply: [0; 128],
            reply_len: 0,
            reply_sent: 0,
            reply_exact: false,
            new_address: None,
            line_coding: [0x00, 0xc2, 0x01, 0, 0, 0, 8], // 115200 baud, 8N1
            host: false,
            configured: false,
            open: false,
            opened: 0,
            ready: false,
            output,
            head: 0,
            tail: 0,
            sending: 0,
            output_odd: false,
            unfinished: false,
            progress: 0,
            stuck: false,
            lost: false,
            input: [0; PACKET],
            input_len: 0,
            input_next: 0,
            input_waiting: None,
            input_odd: false,
            listening: false,
            restart: false,
        }
    }

    /// Do all that is due.
    pub fn poll(&mut self) {
        if self.busy {
            return;
        }
        self.busy = true;
        // In this order: what came before a reset or a request is then in BUFF_STATUS.
        let status = self.hw.read(SIE_STATUS);
        let done = self.hw.read(BUFF_STATUS) & self.armed;
        for endpoint in [CONTROL_IN, CONTROL_OUT, DATA_IN, DATA_OUT] {
            if done & 1 << endpoint != 0 && !self.controller_has(endpoint) {
                self.finish(endpoint);
            }
        }
        if status & BUS_RESET != 0 {
            self.hw.write(SIE_STATUS + CLEAR, BUS_RESET);
            self.reset();
        }
        if status & SETUP_REC != 0 {
            self.setup();
        }
        self.send();
        self.busy = false;
    }

    /// To be called at each timer tick. Only here does input arrive, so an interrupt
    /// handler that reads until there is no more ends, however fast the host sends.
    pub fn tick(&mut self) {
        self.poll();
        if self.busy {
            return;
        }
        if self.input_next == self.input_len {
            if let Some(len) = self.input_waiting.take() {
                self.input_len = len.min(PACKET);
                self.input_next = 0;
                take(&mut self.hw, DATA_OUT_BUFFER, &mut self.input[..self.input_len]);
                self.accept();
            }
        }
        if self.listening && self.input_next < self.input_len {
            self.hw.pend();
        }
    }

    /// From now on, raise an interrupt while there is input.
    pub fn listen(&mut self) {
        self.listening = true;
    }

    pub fn read(&mut self) -> Option<u8> {
        let byte = *self.input[..self.input_len].get(self.input_next)?;
        self.input_next += 1;
        Some(byte)
    }

    /// Queue a byte of output. False if there is no room now, but the host is reading.
    /// If it is not, the byte is dropped, because nobody may ever read.
    pub fn putc(&mut self, byte: u8) -> bool {
        self.poll();
        let mark = if self.lost { LOST } else { &[] };
        if BUFFER - self.head.wrapping_sub(self.tail) <= mark.len() {
            if self.open && !self.stuck && !self.busy {
                return false;
            }
            self.lost = true;
            return true;
        }
        for &byte in mark.iter().chain(&[byte]) {
            self.output[self.head % BUFFER] = byte;
            self.head = self.head.wrapping_add(1);
        }
        self.lost = false;
        true
    }

    /// Whether a program on the host is reading.
    pub fn ready(&self) -> bool {
        self.ready
    }

    /// Wait until the host has all output, or no longer takes any. Then disconnect.
    pub fn close(&mut self) {
        let start = self.hw.micros();
        while self.head != self.tail || self.unfinished || self.armed & 1 << DATA_IN != 0 {
            if self.since(start) > PATIENCE && self.since(self.progress) > PATIENCE {
                break;
            }
            self.poll();
        }
        let start = self.hw.micros();
        while self.open && self.since(start) < CLOSING {
            self.poll();
        }
        self.hw.write(SIE_CTRL + CLEAR, PULLUP_EN);
    }

    /// Whether the LED is on. It flickers while no host has been seen, blinks twice a
    /// second until a host has set us up, then every two seconds, and flashes briefly
    /// once a second while a program has the port open.
    pub fn light(&mut self) -> bool {
        let time = self.hw.micros();
        match (self.host, self.configured, self.open) {
            (false, ..) => time >> 16 & 1 != 0,
            (_, false, _) => time >> 18 & 1 != 0,
            (.., false) => time >> 20 & 1 != 0,
            _ => time >> 16 & 15 == 0,
        }
    }

    fn since(&mut self, start: u32) -> u32 {
        self.hw.micros().wrapping_sub(start)
    }

    fn controller_has(&mut self, endpoint: usize) -> bool {
        self.hw.read(BUFFER_CONTROL + 4 * endpoint) & AVAILABLE != 0
    }

    /// Give the buffer of an endpoint to the controller.
    fn arm(&mut self, endpoint: usize, control: u32) {
        self.armed |= 1 << endpoint;
        self.hw.write(BUFF_STATUS + CLEAR, 1 << endpoint);
        // The controller may read while we write, so AVAILABLE must come last.
        self.hw.write(BUFFER_CONTROL + 4 * endpoint, control);
        self.hw.settle();
        self.hw.write(BUFFER_CONTROL + 4 * endpoint, control | AVAILABLE);
    }

    /// Take back the buffer of an endpoint.
    fn cancel(&mut self, endpoint: usize) {
        if self.armed & 1 << endpoint == 0 {
            return;
        }
        self.hw.write(EP_ABORT_DONE + CLEAR, 1 << endpoint); // one of before
        self.hw.write(EP_ABORT + SET, 1 << endpoint);
        let start = self.hw.micros();
        // The controller may be in the middle of a packet, which takes 50 us.
        while self.hw.read(EP_ABORT_DONE) & 1 << endpoint == 0 && self.since(start) < 1000 {}
        let unused = self.controller_has(endpoint);
        if unused {
            self.armed &= !(1 << endpoint);
            self.hw.write(BUFFER_CONTROL + 4 * endpoint, 0);
        }
        self.hw.write(EP_ABORT + CLEAR, 1 << endpoint);
        self.hw.write(EP_ABORT_DONE + CLEAR, 1 << endpoint);
        if !unused {
            self.finish(endpoint);
        }
    }

    /// The controller has sent or filled the buffer of an endpoint.
    fn finish(&mut self, endpoint: usize) {
        self.armed &= !(1 << endpoint); // `arm` clears the bit in BUFF_STATUS
        let len = (self.hw.read(BUFFER_CONTROL + 4 * endpoint) & LENGTH) as usize;
        match (endpoint, self.stage) {
            (DATA_IN, _) => {
                self.tail = self.tail.wrapping_add(self.sending);
                self.progress = self.hw.micros();
                self.stuck = false;
            }
            (DATA_OUT, _) => self.input_waiting = Some(len),
            (CONTROL_IN, Stage::Reply) => self.send_reply(),
            (CONTROL_IN, Stage::Confirming) => {
                self.stage = Stage::Idle;
                if let Some(address) = self.new_address.take() {
                    self.hw.write(ADDR_ENDP, address as u32);
                }
            }
            (CONTROL_OUT, Stage::LineCoding) => {
                if len == self.line_coding.len() {
                    take(&mut self.hw, CONTROL_BUFFER, &mut self.line_coding);
                    self.restart |= self.line_coding[..4] == 1200u32.to_le_bytes();
                }
                self.confirm();
            }
            (CONTROL_OUT, Stage::Confirmation) => self.stage = Stage::Idle,
            _ => {}
        }
    }

    /// The host starts from scratch. Output that it has not confirmed will be sent again.
    fn reset(&mut self) {
        self.host = true;
        self.stage = Stage::Idle;
        self.new_address = None;
        self.cancel(CONTROL_IN);
        self.cancel(CONTROL_OUT);
        self.configure(false);
        self.hw.write(ADDR_ENDP, 0);
    }

    fn configure(&mut self, on: bool) {
        self.open = false;
        self.ready = false;
        self.cancel(DATA_IN);
        self.cancel(DATA_OUT);
        self.output_odd = false;
        self.input_odd = false;
        self.configured = on;
        for (endpoint, control) in [
            (NOTIFY_IN, INTERRUPT | NOTIFY_BUFFER as u32),
            (DATA_IN, BULK | DATA_IN_BUFFER as u32),
            (DATA_OUT, BULK | DATA_OUT_BUFFER as u32),
        ] {
            let control = if on { ENABLE | EACH_PACKET | control } else { 0 };
            self.hw.write(ENDPOINT_CONTROL + 4 * endpoint, control);
        }
        self.accept();
    }

    /// Let the host send a packet, if there is room for one.
    fn accept(&mut self) {
        if self.configured && self.input_waiting.is_none() && self.armed & 1 << DATA_OUT == 0 {
            let toggle = if self.input_odd { DATA1 } else { 0 };
            self.input_odd = !self.input_odd;
            self.arm(DATA_OUT, PACKET as u32 | toggle);
        }
    }

    /// Hand the next packet of output to the controller, if it is time.
    fn send(&mut self) {
        if self.armed & 1 << DATA_IN != 0 {
            self.stuck |= self.since(self.progress) > PATIENCE;
            return;
        }
        if !self.open {
            return;
        }
        self.ready |= self.since(self.opened) >= OPENING;
        let len = self.head.wrapping_sub(self.tail).min(PACKET);
        if !self.ready || len == 0 && !self.unfinished {
            return;
        }
        let (output, tail) = (&self.output, self.tail);
        fill(&mut self.hw, DATA_IN_BUFFER, len, |i| output[tail.wrapping_add(i) % BUFFER]);
        self.sending = len;
        self.unfinished = len == PACKET;
        self.progress = self.hw.micros();
        let toggle = if self.output_odd { DATA1 } else { 0 };
        self.output_odd = !self.output_odd;
        self.arm(DATA_IN, FULL | toggle | len as u32);
    }

    /// Answer a request on the control endpoint.
    fn setup(&mut self) {
        self.hw.write(SIE_STATUS + CLEAR, SETUP_REC);
        let words = [self.hw.read(SETUP_PACKET), self.hw.read(SETUP_PACKET + 4)];
        if self.hw.read(SIE_STATUS) & SETUP_REC != 0 {
            return; // another came while we read this one; the next poll handles it
        }
        // The host may give up on a request at any time by making a new one. If it does
        // that and goes on before we get here, it may still get the old answer. Linux
        // gives up after seconds, and resets the bus on the way to a new start.
        self.stage = Stage::Idle;
        self.new_address = None;
        self.cancel(CONTROL_IN);
        self.cancel(CONTROL_OUT);

        let [kind, request, ..] = words[0].to_le_bytes();
        let value = (words[0] >> 16) as u16;
        let index = words[1] as u16;
        let length = (words[1] >> 16) as usize;
        match (kind, request) {
            // Status of the device, an interface or an endpoint: nothing to tell.
            (0x80..=0x82, 0) => self.answer(&[0, 0], length),
            // End the halt of an endpoint. None ever halts, but its toggle starts again.
            (0x02, 1) if value == 0 => {
                match index {
                    0x82 => {
                        self.cancel(DATA_IN);
                        self.output_odd = false;
                    }
                    0x02 => {
                        self.cancel(DATA_OUT);
                        self.input_odd = false;
                        self.accept();
                    }
                    _ => {}
                }
                self.confirm();
            }
            (0x00, 5) => {
                self.new_address = Some(value as u8 & 0x7f);
                self.confirm();
            }
            (0x80, 6) => match value {
                0x0100 => self.answer(&DEVICE, length),
                0x0200 => self.answer(&CONFIGURATION, length),
                0x0300 => self.answer(&[4, 3, 0x09, 0x04], length), // language: English
                0x0301 => {
                    let mut text = [0; 2 + 2 * NAME.len()];
                    text[0] = text.len() as u8;
                    text[1] = 3;
                    for (i, byte) in NAME.bytes().enumerate() {
                        text[2 + 2 * i] = byte; // UTF-16
                    }
                    self.answer(&text, length);
                }
                _ => self.refuse(kind & 0x80 == 0 && length > 0),
            },
            (0x80, 8) => self.answer(&[self.configured as u8], length),
            (0x00, 9) if value <= 1 => {
                self.configure(value == 1);
                self.confirm();
            }
            (0x81, 10) => self.answer(&[0], length),
            // Of the class: set and get the line coding, which means nothing to us, and
            // set the control lines.
            (0x21, 0x20) if length == self.line_coding.len() => {
                self.stage = Stage::LineCoding;
                self.arm(CONTROL_OUT, DATA1 | PACKET as u32);
            }
            (0xa1, 0x21) => self.answer(&{ self.line_coding }, length),
            (0x21, 0x22) if self.configured => {
                let open = value & 1 != 0;
                if open && !self.open {
                    self.opened = self.hw.micros();
                    self.ready = false;
                    // A packet may have been waiting since the last program left.
                    self.progress = self.opened;
                    self.stuck = false;
                }
                self.open = open;
                self.confirm();
            }
            _ => self.refuse(kind & 0x80 == 0 && length > 0),
        }
    }

    /// Send up to `length` bytes, as many as the host has asked for.
    fn answer(&mut self, reply: &[u8], length: usize) {
        let len = reply.len().min(length);
        self.reply[..len].copy_from_slice(&reply[..len]);
        self.reply_len = len;
        self.reply_sent = 0;
        self.reply_exact = len == length;
        self.stage = Stage::Reply;
        if length == 0 {
            self.confirm();
        } else {
            self.send_packet();
        }
    }

    fn send_packet(&mut self) {
        let (reply, sent) = (&self.reply, self.reply_sent);
        let len = (self.reply_len - sent).min(PACKET);
        fill(&mut self.hw, CONTROL_BUFFER, len, |i| reply[sent + i]);
        self.reply_sent += len;
        // Packets after a request alternate, from DATA1.
        let toggle = if sent / PACKET % 2 == 0 { DATA1 } else { 0 };
        self.arm(CONTROL_IN, FULL | toggle | len as u32);
    }

    /// A packet of the reply has arrived.
    fn send_reply(&mut self) {
        let len = self.hw.read(BUFFER_CONTROL + 4 * CONTROL_IN) & LENGTH;
        // A short packet ends the reply. If it has none, an empty one follows.
        if len as usize == PACKET && !(self.reply_exact && self.reply_sent == self.reply_len) {
            self.send_packet();
        } else {
            self.stage = Stage::Confirmation;
            self.arm(CONTROL_OUT, DATA1 | PACKET as u32);
        }
    }

    /// Tell the host that its request has been carried out, by an empty packet.
    fn confirm(&mut self) {
        self.stage = Stage::Confirming;
        self.arm(CONTROL_IN, FULL | DATA1);
    }

    /// Tell the host that we do not know its request. The next one clears this.
    fn refuse(&mut self, has_data: bool) {
        self.hw.write(EP_STALL_ARM + SET, 0b11);
        if has_data {
            // This direction is refused only if it has a buffer. Not without need: the
            // controller would fill it if the next request comes with data before we
            // have seen that request.
            self.arm(CONTROL_OUT, STALL | DATA1);
        } else {
            self.hw.write(BUFFER_CONTROL + 4 * CONTROL_IN, STALL);
        }
    }
}
