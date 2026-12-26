//! Runs the USB console of the Pico 2 on a PC, against a model of the controller and a
//! host that does what Linux does. Run by scripts/usb-test.sh.
//!
//! The model is written from section 12.7 of the RP2350 datasheet, not from the driver.
//! It also panics when the driver breaks a rule for sharing memory with the controller.
//! It has no electrical side and no packet errors, and says nothing about clocks and pins.

#[path = "../../crates/firmware/src/board/rp2350_usb.rs"]
#[allow(dead_code)]
mod rp2350_usb;

use rp2350_usb::{Console, Hardware, BUFFER};
use std::cell::RefCell;
use std::collections::VecDeque;
use std::rc::Rc;

const REGISTERS: usize = 0x1_0000;
const AVAILABLE: u32 = 1 << 10;
const STALL: u32 = 1 << 11;
const FULL: u32 = 1 << 15;

#[derive(Default)]
struct Model {
    memory: Vec<u32>,
    address: u32,
    main: u32,
    sie_control: u32,
    sie_status: u32,
    buff_status: u32,
    abort: u32,
    abort_done: u32,
    stall_arm: u32,
    muxing: u32,
    power: u32,
    time: u32,
    pended: usize,
    /// Buffer controls written since the last `settle`.
    fresh: u32,
}

#[derive(Debug, PartialEq, Clone)]
enum Answer {
    /// Nobody at that address and endpoint.
    Nothing,
    Nak,
    Stall,
    Ack,
    /// The toggle and the bytes.
    Data(bool, Vec<u8>),
}

impl Model {
    fn control(&self, endpoint: usize) -> u32 {
        self.memory[(0x80 + 4 * endpoint) / 4]
    }

    /// The buffer of an endpoint, or None if it is off.
    fn buffer(&self, endpoint: usize) -> Option<usize> {
        if endpoint < 2 {
            return Some(0x100);
        }
        let control = self.memory[endpoint];
        (control >> 31 != 0).then_some(control as usize & 0xffc0)
    }

    fn connected(&self) -> bool {
        self.main == 1 && self.muxing == 0b1001 && self.power == 0b1100 && self.sie_control >> 16 & 1 != 0
    }

    fn done(&mut self, endpoint: usize, control: u32) {
        self.memory[(0x80 + 4 * endpoint) / 4] = control;
        let each_packet = if endpoint < 2 { self.sie_control } else { self.memory[endpoint] };
        if each_packet >> 29 & 1 != 0 {
            self.buff_status |= 1 << endpoint;
        }
    }

    fn stalls(&self, endpoint: usize) -> bool {
        self.control(endpoint) & STALL != 0 && (endpoint >= 2 || self.stall_arm >> endpoint & 1 != 0)
    }

    fn token_in(&mut self, address: u32, number: usize) -> Answer {
        let endpoint = 2 * number;
        if !self.connected() || address != self.address {
            return Answer::Nothing;
        }
        let Some(buffer) = self.buffer(endpoint) else { return Answer::Nothing };
        let control = self.control(endpoint);
        if self.stalls(endpoint) {
            return Answer::Stall;
        }
        if self.abort >> endpoint & 1 != 0 || control & AVAILABLE == 0 || control & FULL == 0 {
            return Answer::Nak;
        }
        let len = control as usize & 0x3ff;
        assert!(len <= 64);
        let bytes = (0..len).map(|i| self.memory[(buffer + i) / 4].to_le_bytes()[i % 4]).collect();
        self.done(endpoint, control & !(AVAILABLE | FULL));
        Answer::Data(control >> 13 & 1 != 0, bytes)
    }

    fn token_out(&mut self, address: u32, number: usize, toggle: bool, bytes: &[u8]) -> Answer {
        let endpoint = 2 * number + 1;
        if !self.connected() || address != self.address {
            return Answer::Nothing;
        }
        let Some(buffer) = self.buffer(endpoint) else { return Answer::Nothing };
        let control = self.control(endpoint);
        if self.abort >> endpoint & 1 != 0 || control & AVAILABLE == 0 || control & FULL != 0 {
            return Answer::Nak;
        }
        if self.stalls(endpoint) {
            return Answer::Stall;
        }
        assert_eq!(control >> 13 & 1 != 0, toggle, "the driver expects the wrong toggle on {endpoint}");
        assert!(bytes.len() <= control as usize & 0x3ff);
        for (i, &byte) in bytes.iter().enumerate() {
            let word = &mut self.memory[(buffer + i) / 4];
            *word = *word & !(0xff << (i % 4 * 8)) | (byte as u32) << (i % 4 * 8);
        }
        self.done(endpoint, FULL | control & 1 << 13 | bytes.len() as u32);
        Answer::Ack
    }

    fn setup(&mut self, address: u32, packet: [u8; 8]) -> Answer {
        if !self.connected() || address != self.address {
            return Answer::Nothing;
        }
        self.memory[0] = u32::from_le_bytes(packet[..4].try_into().unwrap());
        self.memory[1] = u32::from_le_bytes(packet[4..].try_into().unwrap());
        self.stall_arm = 0;
        self.sie_status |= 1 << 17;
        Answer::Ack
    }

    fn write_memory(&mut self, offset: usize, value: u32) {
        assert!(offset % 4 == 0 && offset < 0x1000, "no memory at {offset:#x}");
        if (0x80..0x100).contains(&offset) {
            let endpoint = (offset - 0x80) / 4;
            let old = self.control(endpoint);
            if old & AVAILABLE != 0 {
                assert!(self.abort_done >> endpoint & 1 != 0, "buffer {endpoint} is in use by the controller");
            }
            if value & AVAILABLE != 0 {
                assert_eq!(old, value & !AVAILABLE, "AVAILABLE must come after the rest");
                assert!(self.fresh >> endpoint & 1 == 0, "AVAILABLE came too early");
                assert!(self.buff_status >> endpoint & 1 == 0, "an old packet is still reported");
            }
            self.fresh |= 1 << endpoint;
        } else if offset >= 0x100 {
            for endpoint in 0..32 {
                let used = self.control(endpoint) & AVAILABLE != 0 && self.control(endpoint) & STALL == 0;
                let here = self.buffer(endpoint).is_some_and(|b| (b..b + 64).contains(&offset));
                assert!(!(used && here), "the buffer of {endpoint} is in use by the controller");
            }
        }
        self.memory[offset / 4] = value;
    }
}

#[derive(Clone)]
struct Shared(Rc<RefCell<Model>>);

impl Hardware for Shared {
    fn read(&mut self, offset: usize) -> u32 {
        let mut model = self.0.borrow_mut();
        model.time = model.time.wrapping_add(1);
        match offset {
            0..0x1000 => model.memory[offset / 4],
            0x1_0050 => model.sie_status,
            0x1_0058 => model.buff_status,
            0x1_0064 => model.abort_done,
            _ => panic!("read of {offset:#x}"),
        }
    }

    fn write(&mut self, offset: usize, value: u32) {
        let mut model = self.0.borrow_mut();
        if offset < REGISTERS {
            return model.write_memory(offset, value);
        }
        let model = &mut *model;
        let register = match offset & 0xfff {
            0x00 => &mut model.address,
            0x40 => &mut model.main,
            0x4c => &mut model.sie_control,
            0x50 => &mut model.sie_status,
            0x58 => &mut model.buff_status,
            0x60 => &mut model.abort,
            0x64 => &mut model.abort_done,
            0x68 => &mut model.stall_arm,
            0x74 => &mut model.muxing,
            0x78 => &mut model.power,
            _ => panic!("write to {offset:#x}"),
        };
        match offset >> 12 & 3 {
            0 => *register = value,
            2 => *register |= value,
            3 => *register &= !value,
            _ => panic!("write to {offset:#x}"),
        }
        model.abort_done |= model.abort;
    }

    fn settle(&mut self) {
        self.0.borrow_mut().fresh = 0;
    }

    fn micros(&mut self) -> u32 {
        let mut model = self.0.borrow_mut();
        model.time = model.time.wrapping_add(1);
        model.time
    }

    fn pend(&mut self) {
        self.0.borrow_mut().pended += 1;
    }
}

/// The device, and a host with what it knows about the device.
struct Bench {
    console: Console<Shared>,
    model: Rc<RefCell<Model>>,
    address: u32,
    toggle_in: bool,
    toggle_out: bool,
    /// All output that the host has received.
    received: Vec<u8>,
}

impl Bench {
    fn new() -> Self {
        Self::at(0)
    }

    fn at(time: u32) -> Self {
        // As after reset, with rubbish in the memory.
        let model =
            Model { memory: vec![0x1234_5278; 0x400], main: 0b100, sie_control: 1 << 15, time, ..Model::default() };
        let model = Rc::new(RefCell::new(model));
        // The driver may clear the memory only while the controller is off.
        for endpoint in 0..32 {
            model.borrow_mut().memory[0x20 + endpoint] = 0;
        }
        let console = Console::new(Shared(model.clone()), Box::leak(Box::new([0; BUFFER])));
        assert!(model.borrow().connected());
        Bench { console, model, address: 0, toggle_in: false, toggle_out: false, received: Vec::new() }
    }

    /// Let a millisecond pass, at the end of which the device gets a tick.
    fn tick(&mut self) {
        let mut model = self.model.borrow_mut();
        model.time = model.time.wrapping_add(1000);
        drop(model);
        self.console.tick();
    }

    fn bus_reset(&mut self) {
        self.model.borrow_mut().sie_status |= 1 << 19;
        self.address = 0;
        for _ in 0..20 {
            self.tick();
        }
        assert_eq!(self.model.borrow().address, 0);
    }

    /// Repeat a transaction while the device says "not yet", as hosts do.
    fn retry(&mut self, mut transaction: impl FnMut(&mut Model) -> Answer) -> Answer {
        for _ in 0..10 {
            let answer = transaction(&mut self.model.borrow_mut());
            if answer != Answer::Nak {
                return answer;
            }
            self.tick();
        }
        Answer::Nak
    }

    /// A control transfer that reads. None if the device refuses.
    fn get(&mut self, kind: u8, request: u8, value: u16, index: u16, length: u16) -> Option<Vec<u8>> {
        let address = self.address;
        self.start(kind, request, value, index, length);
        let (mut bytes, mut toggle) = (Vec::new(), true);
        loop {
            match self.retry(|m| m.token_in(address, 0)) {
                Answer::Data(t, data) => {
                    assert_eq!(t, toggle, "toggle in a control transfer");
                    toggle = !toggle;
                    bytes.extend(&data);
                    assert!(bytes.len() <= length as usize, "more than asked for");
                    if data.len() < 64 || bytes.len() == length as usize {
                        break;
                    }
                }
                Answer::Stall => return None,
                other => panic!("{other:?}"),
            }
        }
        assert_eq!(self.retry(|m| m.token_out(address, 0, true, &[])), Answer::Ack);
        Some(bytes)
    }

    fn start(&mut self, kind: u8, request: u8, value: u16, index: u16, length: u16) {
        let mut packet = [kind, request, 0, 0, 0, 0, 0, 0];
        for (i, word) in [value, index, length].into_iter().enumerate() {
            packet[2 + 2 * i..][..2].copy_from_slice(&word.to_le_bytes());
        }
        let answer = self.model.borrow_mut().setup(self.address, packet);
        assert_eq!(answer, Answer::Ack, "nobody at address {}", self.address);
    }

    /// A control transfer that writes. False if the device refuses.
    fn set(&mut self, kind: u8, request: u8, value: u16, index: u16, bytes: &[u8]) -> bool {
        let address = self.address;
        self.start(kind, request, value, index, bytes.len() as u16);
        if !bytes.is_empty() {
            match self.retry(|m| m.token_out(address, 0, true, bytes)) {
                Answer::Ack => {}
                Answer::Stall => return false,
                other => panic!("{other:?}"),
            }
        }
        match self.retry(|m| m.token_in(address, 0)) {
            Answer::Data(true, data) if data.is_empty() => true,
            Answer::Stall => false,
            other => panic!("{other:?}"),
        }
    }

    /// Up to the point where a driver may bind, as Linux does it.
    fn enumerate(&mut self) {
        self.bus_reset();
        let first = self.get(0x80, 6, 0x0100, 0, 64).unwrap();
        assert_eq!((first.len(), first[0], first[1], first[7]), (18, 18, 1, 64));
        self.bus_reset();
        assert!(self.set(0, 5, 17, 0, &[]));
        self.tick(); // Linux waits for 10 ms
        self.address = 17;
        assert_eq!(self.get(0x80, 6, 0x0100, 0, 18).unwrap(), first);
        assert_eq!(self.get(0x80, 6, 0x0600, 0, 10), None, "no other speed");
        let head = self.get(0x80, 6, 0x0200, 0, 9).unwrap();
        let total = u16::from_le_bytes([head[2], head[3]]);
        let all = self.get(0x80, 6, 0x0200, 0, total).unwrap();
        assert_eq!((all.len(), &all[..9]), (total as usize, &head[..]));
        check_configuration(&all);
        assert_eq!(self.get(0x80, 6, 0x0300, 0, 255).unwrap(), [4, 3, 9, 4]);
        let name = self.get(0x80, 6, 0x0300 | first[15] as u16, 0x0409, 255).unwrap();
        assert_eq!(name[0] as usize, name.len());
        let units: Vec<u16> = name[2..].chunks(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect();
        assert_eq!(String::from_utf16(&units).unwrap(), "verus-kernel console");
        self.select();
    }

    fn select(&mut self) {
        assert!(self.set(0, 9, 1, 0, &[]));
        (self.toggle_in, self.toggle_out) = (false, false);
        // The driver for serial ports.
        assert!(self.set(0x21, 0x22, 0, 0, &[]));
        assert!(self.set(0x21, 0x20, 0, 0, &[0x80, 0x25, 0, 0, 0, 0, 8]));
        assert_eq!(self.get(0xa1, 0x21, 0, 0, 7).unwrap(), [0x80, 0x25, 0, 0, 0, 0, 8]);
    }

    fn open(&mut self) {
        assert!(self.set(0x21, 0x22, 3, 0, &[]));
    }

    /// Ask for output once. False if there was none.
    fn receive(&mut self) -> bool {
        match self.model.borrow_mut().token_in(self.address, 2) {
            Answer::Data(toggle, bytes) => {
                assert_eq!(toggle, self.toggle_in, "toggle of output");
                self.toggle_in = !self.toggle_in;
                self.received.extend(bytes);
                true
            }
            Answer::Nak => false,
            other => panic!("{other:?}"),
        }
    }

    /// Receive until nothing has come for a while.
    fn receive_all(&mut self) {
        let mut quiet = 0;
        while quiet < 100 {
            quiet = if self.receive() { 0 } else { quiet + 1 };
            self.tick();
        }
    }

    fn transmit(&mut self, bytes: &[u8]) -> bool {
        match self.model.borrow_mut().token_out(self.address, 2, self.toggle_out, bytes) {
            Answer::Ack => {
                self.toggle_out = !self.toggle_out;
                true
            }
            Answer::Nak => false,
            other => panic!("{other:?}"),
        }
    }

    /// Print like the kernel does: spin until there is room. Gives the milliseconds it took.
    fn print(&mut self, bytes: &[u8], reading: bool) -> usize {
        let mut waited = 0;
        for &byte in bytes {
            while !self.console.putc(byte) {
                let time = self.model.borrow().time.wrapping_add(1000);
                self.model.borrow_mut().time = time;
                waited += 1;
                assert!(waited < 5000, "putc never gives up");
                if reading {
                    self.receive();
                }
            }
        }
        waited
    }
}

/// Walk through the descriptors as a host would.
fn check_configuration(bytes: &[u8]) {
    let (mut at, mut interfaces, mut endpoints, mut announced) = (0, 0, Vec::new(), 0);
    while at < bytes.len() {
        let one = &bytes[at..][..bytes[at] as usize];
        match one[1] {
            2 => assert_eq!((one[4], one[5]), (2, 1)),
            4 => {
                assert_eq!(one[2], interfaces);
                interfaces += 1;
                announced += one[4] as usize;
            }
            5 => endpoints.push((one[2], one[3], one[4])),
            0x24 if one[2] == 6 => assert_eq!((one[3], one[4]), (0, 1)),
            0x24 => {}
            other => panic!("descriptor {other}"),
        }
        at += one.len();
    }
    assert_eq!((at, interfaces, announced), (bytes.len(), 2, 3));
    assert_eq!(endpoints, [(0x81, 3, 8), (0x82, 2, 64), (0x02, 2, 64)]);
}

fn text(len: usize) -> Vec<u8> {
    (0..len).map(|i| b"0123456789abcdefghijklmnopqrstuvwxyz\n"[i % 37]).collect()
}

/// A fixed sequence of numbers that look random.
struct Random(u32);
impl Random {
    fn below(&mut self, limit: u32) -> u32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 17;
        self.0 ^= self.0 << 5;
        self.0 % limit
    }
}

#[test]
fn early_output_arrives_once_the_port_is_open() {
    let mut b = Bench::new();
    b.print(b"verus-kernel: boot ok\n", false);
    b.enumerate();
    b.receive_all();
    assert_eq!(b.received, b"", "nobody has opened the port");
    b.open();
    assert!(!b.receive() && !b.console.ready(), "the terminal is not set up yet");
    b.receive_all();
    assert!(b.console.ready());
    assert_eq!(b.received, b"verus-kernel: boot ok\n");
}

#[test]
fn address_counts_only_after_confirmation() {
    let mut b = Bench::new();
    b.bus_reset();
    b.start(0, 5, 9, 0, 0);
    for _ in 0..5 {
        b.tick();
        assert_eq!(b.model.borrow().address, 0);
    }
    assert_eq!(b.model.borrow_mut().token_in(9, 0), Answer::Nothing);
    assert_eq!(b.model.borrow_mut().token_in(0, 0), Answer::Data(true, vec![]));
    b.tick();
    assert_eq!(b.model.borrow().address, 9);
    // One that is never confirmed never counts.
    b.address = 9;
    b.start(0, 5, 10, 0, 0);
    b.tick();
    b.start(0x80, 8, 0, 0, 1);
    b.tick();
    assert_eq!(b.model.borrow_mut().token_in(9, 0), Answer::Data(true, vec![0]));
    b.tick();
    assert_eq!(b.model.borrow().address, 9);
}

#[test]
fn reset_at_any_point_of_enumeration() {
    for steps in 0..40 {
        let mut b = Bench::new();
        b.print(b"hello\n", false);
        b.bus_reset();
        // A transfer that breaks off after some transactions.
        b.start(0x80, 6, 0x0200, 0, 255);
        for _ in 0..1 + steps % 5 {
            b.tick();
        }
        for _ in 0..steps / 10 {
            b.model.borrow_mut().token_in(0, 0);
            b.tick();
        }
        if steps % 2 != 0 {
            // Without a reset, too, the host may start again.
            b.start(0x80, 8, 0, 0, 1);
            b.tick();
            assert_eq!(b.model.borrow_mut().token_in(0, 0), Answer::Data(true, vec![0]));
        }
        b.enumerate();
        b.open();
        b.receive_all();
        assert_eq!(b.received, b"hello\n");
    }
}

#[test]
fn unknown_requests_are_refused_and_harmless() {
    let mut b = Bench::new();
    b.enumerate();
    for (kind, request, value, length) in [
        (0x80, 6, 0x0302, 255), // a string that we do not have
        (0x80, 6, 0x03ee, 18),  // Windows asks for this
        (0x80, 6, 0x0f00, 5),
        (0xc0, 1, 0, 4),
        (0xa1, 0x99, 0, 4),
    ] {
        assert_eq!(b.get(kind, request, value, 0, length), None);
        assert_eq!(b.get(0x80, 8, 0, 0, 1).unwrap(), [1]);
    }
    assert!(!b.set(0, 9, 2, 0, &[]), "no such configuration");
    assert!(!b.set(0, 3, 1, 0, &[]), "no remote wakeup");
    assert!(!b.set(0x40, 1, 0, 0, &[1, 2, 3]));
    assert_eq!(b.get(0x80, 8, 0, 0, 1).unwrap(), [1]);
    assert!(!b.set(0x21, 0x20, 0, 0, &[1, 2, 3]), "a line coding has 7 bytes");
    assert_eq!(b.get(0x80, 0, 0, 0, 2).unwrap(), [0, 0]);
    assert_eq!(b.get(0x81, 10, 0, 1, 1).unwrap(), [0]);
    b.open();
    b.print(b"fine\n", true);
    b.receive_all();
    assert_eq!(b.received, b"fine\n");
}

#[test]
fn long_output_ends_with_a_short_packet() {
    for len in [1, 63, 64, 65, 128, 1000, BUFFER, 3 * BUFFER + 64] {
        let mut b = Bench::new();
        b.enumerate();
        b.open();
        b.print(&text(len), true);
        b.receive_all();
        assert_eq!(b.received, text(len));
        // Linux hands over what it has at a packet that is not full.
        assert!(!b.receive());
        let packets = b.toggle_in as usize;
        if len == 64 {
            assert_ne!(packets, 1, "an empty packet must follow the full one");
        }
    }
}

#[test]
fn full_packet_is_followed_by_an_empty_one() {
    let mut b = Bench::new();
    b.print(&text(128), false);
    b.enumerate();
    b.open();
    let mut lengths = Vec::new();
    for _ in 0..200 {
        let before = b.received.len();
        if b.receive() {
            lengths.push(b.received.len() - before);
        }
        b.tick();
    }
    assert_eq!(lengths, [64, 64, 0]);
}

#[test]
fn without_a_reader_output_is_dropped_but_never_blocks() {
    let mut b = Bench::new();
    assert_eq!(b.print(&text(3 * BUFFER), false), 0, "no host");
    b.enumerate();
    assert_eq!(b.print(&text(BUFFER), false), 0, "port not open");
    b.open();
    b.receive_all();
    assert_eq!(b.received, text(BUFFER), "the oldest output is kept");
    b.received.clear();
    b.print(b"again\n", true);
    b.receive_all();
    assert_eq!(b.received, b"\n[output lost]\nagain\n");
}

#[test]
fn a_reader_that_stops_delays_output_only_once() {
    let mut b = Bench::new();
    b.enumerate();
    b.open();
    for _ in 0..100 {
        b.tick();
    }
    let waited = b.print(&text(3 * BUFFER), false);
    assert!((400..=600).contains(&waited), "waited {waited} ms");
    assert_eq!(b.print(&text(BUFFER), false), 0);
    // It reads again: from then on nothing is missing.
    b.receive_all();
    b.received.clear();
    b.print(&text(2 * BUFFER), true);
    b.receive_all();
    assert_eq!(b.received, [b"\n[output lost]\n".to_vec(), text(2 * BUFFER)].concat());
}

#[test]
fn a_slow_reader_gets_everything() {
    let mut b = Bench::new();
    b.enumerate();
    b.open();
    let mut expected = VecDeque::from(text(2 * BUFFER));
    let mut wait = 0;
    for ms in 0..60_000 {
        while let Some(&byte) = expected.front() {
            if !b.console.putc(byte) {
                break;
            }
            expected.pop_front();
        }
        b.tick();
        if ms >= wait {
            b.receive();
            wait = ms + 300;
        }
    }
    assert!(expected.is_empty());
    assert_eq!(b.received, text(2 * BUFFER));
}

#[test]
fn reopened_port_continues() {
    let mut b = Bench::new();
    b.enumerate();
    b.open();
    b.receive_all();
    assert!(b.set(0x21, 0x22, 0, 0, &[]));
    // One packet is already on its way when the reader leaves.
    b.open();
    for _ in 0..100 {
        b.tick();
    }
    b.print(&text(100), false);
    assert!(b.set(0x21, 0x22, 0, 0, &[]));
    b.print(&text(BUFFER)[100..], false);
    for _ in 0..2000 {
        b.tick();
    }
    b.open();
    assert!(!b.console.putc(b'!'), "there is a reader again, so wait for it");
    b.receive_all();
    assert!(b.console.putc(b'!'));
    b.receive_all();
    assert_eq!(b.received, [text(BUFFER), b"!".to_vec()].concat());
}

#[test]
fn input_arrives_complete_and_wakes_the_reader() {
    let mut b = Bench::new();
    b.enumerate();
    b.open();
    let sent = text(1000);
    let (mut packets, mut got, mut interrupts) = (sent.chunks(64).peekable(), Vec::new(), 0);
    for ms in 0..2000 {
        if packets.peek().is_some_and(|p| b.transmit(p)) {
            packets.next();
        }
        b.tick();
        if ms < 50 {
            assert_eq!(b.model.borrow().pended, 0, "nobody listens yet");
        } else if ms == 50 {
            b.console.listen();
        } else if b.model.borrow().pended > interrupts {
            interrupts = b.model.borrow().pended;
            // The handler reads until there is no more, which must end, even though
            // the host sends as fast as it can and the handler prints.
            let mut one_run = 0;
            while let Some(byte) = b.console.read() {
                got.push(byte);
                b.console.putc(byte);
                if packets.peek().is_some_and(|p| b.transmit(p)) {
                    packets.next();
                }
                one_run += 1;
                assert!(one_run <= 64);
            }
        }
        b.receive();
    }
    assert_eq!(got, sent);
    assert_eq!(b.received, sent);
    let before = b.model.borrow().pended;
    b.tick();
    assert_eq!(b.model.borrow().pended, before, "no interrupt without input");
}

#[test]
fn a_handler_that_leaves_bytes_is_called_again() {
    let mut b = Bench::new();
    b.enumerate();
    b.open();
    b.console.listen();
    assert!(b.transmit(b"abc"));
    for byte in b"abc" {
        let before = b.model.borrow().pended;
        b.tick();
        assert_eq!(b.model.borrow().pended, before + 1);
        assert_eq!(b.console.read(), Some(*byte));
    }
    assert_eq!(b.console.read(), None);
}

#[test]
fn restarted_toggles() {
    let mut b = Bench::new();
    b.enumerate();
    b.open();
    b.print(b"one", true);
    b.receive_all();
    assert!(b.transmit(b"x"));
    b.tick();
    assert!(b.transmit(b"y"), "the first packet has been taken");
    // A packet waits in each direction. The host ends a halt that there never was.
    b.console.putc(b'!');
    b.tick();
    assert!(b.set(0x02, 1, 0, 0x82, &[]) && b.set(0x02, 1, 0, 0x02, &[]));
    (b.toggle_in, b.toggle_out) = (false, false);
    b.receive_all();
    assert_eq!(b.received, b"one!");
    let mut got = vec![b.console.read().unwrap()];
    b.tick();
    got.extend(b.console.read());
    assert!(b.transmit(b"z"));
    b.tick();
    got.extend(b.console.read());
    assert_eq!(got, b"xyz");
}

#[test]
fn time_may_wrap_around() {
    for before in [0, 40_000, 100_000, 300_000] {
        let mut b = Bench::at(0u32.wrapping_sub(before));
        b.enumerate();
        b.open();
        b.print(&text(3 * BUFFER), true);
        b.receive_all();
        assert_eq!(b.received, text(3 * BUFFER));
    }
}

#[test]
fn close_sends_the_rest_and_disconnects() {
    // Without a host, and with one that does not read: it ends all the same.
    for with_host in [false, true] {
        let mut b = Bench::new();
        if with_host {
            b.enumerate();
            b.open();
        }
        b.print(b"verus-kernel: exit 0\n", false);
        let start = b.model.borrow().time;
        b.console.close();
        let model = b.model.borrow();
        assert!(!model.connected() && model.time - start < 1_000_000);
    }
    // With a reader. The device spins in `close`, so the host runs inside of `micros`.
    struct Reading(Shared, Rc<RefCell<Vec<u8>>>);
    impl Hardware for Reading {
        fn read(&mut self, offset: usize) -> u32 {
            self.0.read(offset)
        }
        fn write(&mut self, offset: usize, value: u32) {
            self.0.write(offset, value)
        }
        fn settle(&mut self) {
            self.0.settle()
        }
        fn micros(&mut self) -> u32 {
            let answer = self.0 .0.borrow_mut().token_in(0, 2);
            if let Answer::Data(_, bytes) = answer {
                self.1.borrow_mut().extend(bytes);
            }
            self.0 .0.borrow_mut().time += 50;
            self.0.micros()
        }
        fn pend(&mut self) {}
    }
    let model = Bench::new().model;
    *model.borrow_mut() = Model { memory: vec![0; 0x400], ..Model::default() };
    let got = Rc::new(RefCell::new(Vec::new()));
    let hw = Reading(Shared(model.clone()), got.clone());
    let mut console = Console::new(hw, Box::leak(Box::new([0; BUFFER])));
    for packet in [[0, 9, 1, 0, 0, 0, 0, 0], [0x21, 0x22, 1, 0, 0, 0, 0, 0]] {
        model.borrow_mut().setup(0, packet);
        console.tick();
        assert_eq!(model.borrow_mut().token_in(0, 0), Answer::Data(true, vec![]));
        console.tick();
    }
    for byte in text(BUFFER) {
        assert!(console.putc(byte));
    }
    console.close();
    assert_eq!(*got.borrow(), text(BUFFER));
    assert!(!model.borrow().connected());
}

#[test]
fn slow_baud_rate_asks_for_a_restart() {
    let mut b = Bench::new();
    b.enumerate();
    assert!(!b.console.restart);
    assert!(b.set(0x21, 0x20, 0, 0, &[0xb0, 4, 0, 0, 0, 0, 8]));
    b.tick();
    assert!(b.console.restart);
}

#[test]
fn light_tells_the_state() {
    // How often the LED changes in 8.4 s, and for how long it is lit.
    fn watch(b: &mut Bench) -> (usize, usize) {
        let start = b.model.borrow().time;
        let light: Vec<bool> = (0..128)
            .map(|i| {
                b.model.borrow_mut().time = (start | 0xffff) + (i << 16) + 0x100;
                b.console.light()
            })
            .collect();
        (light.windows(2).filter(|w| w[0] != w[1]).count(), light.iter().filter(|l| **l).count())
    }
    let mut b = Bench::new();
    assert_eq!(watch(&mut b), (127, 64));
    b.bus_reset();
    assert_eq!((watch(&mut b).0 + 1) / 2, 16);
    b.enumerate();
    assert_eq!((watch(&mut b).0 + 1) / 2, 4);
    b.open();
    assert_eq!(watch(&mut b).1, 8);
}

/// Everything at once, in random order. Neither direction may lose, repeat or swap a byte.
#[test]
fn random_traffic_with_resets() {
    for seed in 1..300u32 {
        let mut random = Random(seed.wrapping_mul(0x9e37_79b1));
        let mut b = Bench::at(seed.wrapping_mul(0x1234_5677));
        let (mut printed, mut sent, mut got) = (Vec::new(), Vec::new(), Vec::new());
        b.enumerate();
        b.open();
        b.console.listen();
        for _ in 0..3000 {
            match random.below(1000) {
                0..400 => {
                    b.receive();
                }
                400..600 => {
                    let bytes: Vec<u8> = (0..random.below(65)).map(|_| random.below(256) as u8).collect();
                    if b.transmit(&bytes) {
                        sent.extend(bytes);
                    }
                }
                600..800 => {
                    for _ in 0..random.below(200) {
                        let byte = random.below(256) as u8;
                        if b.console.putc(byte) {
                            printed.push(byte);
                        }
                    }
                }
                800..900 => b.tick(),
                900..990 => {
                    for _ in 0..random.below(80) {
                        got.extend(b.console.read());
                    }
                }
                990..993 => {
                    assert!(b.set(0x02, 1, 0, 0x82, &[]) && b.set(0x02, 1, 0, 0x02, &[]));
                    (b.toggle_in, b.toggle_out) = (false, false);
                }
                993..996 => {
                    b.select();
                    b.open();
                }
                996..998 => assert_eq!(b.get(0x80, 6, 0x0302, 0, 255), None),
                _ => {
                    b.enumerate();
                    b.open();
                }
            }
        }
        for _ in 0..3000 {
            b.receive();
            b.tick();
            while let Some(byte) = b.console.read() {
                got.push(byte);
            }
        }
        assert!(got == sent, "input, seed {seed}");
        assert!(b.received == printed, "output, seed {seed}");
    }
}
