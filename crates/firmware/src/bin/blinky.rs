//! Blinks the LED of the board, forever. Tasks cannot reach devices, so the kernel
//! switches it for them. In QEMU there is only the text.
#![no_std]
#![no_main]

use firmware::{println, tasks};

firmware::app!(tasks: [(1, blinky)]);

extern "C" fn blinky() -> ! {
    loop {
        tasks::led(true);
        println!("blinky: on");
        tasks::sleep(500);
        tasks::led(false);
        println!("blinky: off");
        tasks::sleep(500);
    }
}
