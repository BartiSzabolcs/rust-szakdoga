#![no_std]
#![no_main]

use panic_halt as _;
use rp235x_hal as hal;
use cortex_m::singleton;
use hal::pac;
use hal::dma::{single_buffer, DMAExt};
use usb_device::{class_prelude::*, prelude::*};
use usbd_serial::SerialPort;

#[link_section = ".start_block"]
#[used]
pub static IMAGE_DEF: hal::block::ImageDef = hal::block::ImageDef::secure_exe();
// RP2350 külső kristályoszcillátor frekvenciája
const XTAL_FREQ_HZ: u32 = 12_000_000u32;
// Buffer mérete: 1000 minta (round-robin 2 csatornán) = ~2000 ms chunk idő.
const BUFFER_SIZE: usize = 1000;

#[rp235x_hal::entry]
fn main() -> ! {
    let mut pac = pac::Peripherals::take().unwrap();
    let _core = cortex_m::Peripherals::take().unwrap();
    let mut watchdog = hal::Watchdog::new(pac.WATCHDOG);
    let clocks = hal::clocks::init_clocks_and_plls(
        XTAL_FREQ_HZ,
        pac.XOSC,
        pac.CLOCKS,
        pac.PLL_SYS,
        pac.PLL_USB,
        &mut pac.RESETS,
        &mut watchdog,
    )
    .unwrap();

    // SIO (Single-cycle I/O) blokk inicializálása – szükséges a GPIO lábakhoz
    let sio = hal::Sio::new(pac.SIO);
    let usb_bus = UsbBusAllocator::new(hal::usb::UsbBus::new(
        pac.USB,
        pac.USB_DPRAM,
        clocks.usb_clock,
        true,
        &mut pac.RESETS,
    ));
    let mut serial = SerialPort::new(&usb_bus);
     let mut usb_dev = UsbDeviceBuilder::new(&usb_bus, UsbVidPid(0x16c0, 0x27dd))
        .strings(&[StringDescriptors::default()
            .manufacturer("HA8KDA")
            .product("Serial port")
            .serial_number("TEST")])
        .unwrap()
        .max_packet_size_0(64)
        .unwrap()
        .device_class(2)
        .build();

        // GPIO lábak inicializálása az IO_BANK0 perifériához
        let pins = hal::gpio::Pins::new(
            pac.IO_BANK0,
            pac.PADS_BANK0,
            sio.gpio_bank0,
            &mut pac.RESETS,
        );
        // DMA vezérlő inicializálása; a csatornák (ch0, ch1, ...) a split után érhetők el
        let dma = pac.DMA.split(&mut pac.RESETS);
        // ADC inicializálása; GP26 = 1. EMG csatorna, GP27 = 2. EMG csatorna
        let mut adc = hal::Adc::new(pac.ADC, &mut pac.RESETS);
        let mut adc_pin_0 = hal::adc::AdcPin::new(pins.gpio26.into_floating_input()).unwrap();
        let adc_pin_1 = hal::adc::AdcPin::new(pins.gpio27.into_floating_input()).unwrap();


    // Két statikus DMA puffer ping-pong működéshez.
    let buf_a = singleton!(: [u16; BUFFER_SIZE] = [0; BUFFER_SIZE]).unwrap();
    let buf_b = singleton!(: [u16; BUFFER_SIZE] = [0; BUFFER_SIZE]).unwrap();

    // ADC FIFO konfigurálása: 48 MHz / 48000 = 1000 Hz összesített mintavételi ráta,
    // round-robin 2 csatornán → 500 Hz / csatorna; DMA-ra kapcsolva
    let mut adc_fifo = adc
        .build_fifo()
        .clock_divider(47999, 0)
        .set_channel(&mut adc_pin_0)
        .round_robin((&adc_pin_0, &adc_pin_1))
        .enable_dma()
        .start_paused();

    let mut dma_transfer = Some(
        single_buffer::Config::new(dma.ch0, adc_fifo.dma_read_target(), buf_a).start()
    );
    let mut idle_buf: Option<&'static mut [u16; BUFFER_SIZE]> = Some(buf_b);
    let mut send_buf: Option<&'static mut [u16; BUFFER_SIZE]> = None;
    let mut send_progress: usize = 0;
    adc_fifo.resume();
    let mut is_streaming = false;

    loop {
        // USB parancsok fogadása a PC-ről: 'W'/'w' = adatfolyam indítása, 'X'/'x' = leállítása
        if usb_dev.poll(&mut [&mut serial]) {
            let mut rx_buf = [0u8; 8];
            if let Ok(count) = serial.read(&mut rx_buf) {
                for i in 0..count {
                    match rx_buf[i] as char {
                        'W' | 'w' => is_streaming = true,
                        'X' | 'x' => is_streaming = false,
                        _ => {}
                    }
                }
            }
        }

        // Non-blokkoló USB küldés: csak annyit írunk, amennyit az endpoint azonnal elfogad.
        if is_streaming {
            if let Some(buf) = send_buf.as_ref() {
                let raw_ptr = buf.as_ptr() as *const u8;
                let byte_len = buf.len() * 2;
                let bytes = unsafe { core::slice::from_raw_parts(raw_ptr, byte_len) };

                if send_progress < bytes.len() {
                    if let Ok(written) = serial.write(&bytes[send_progress..]) {
                        if written > 0 {
                            send_progress += written;
                        }
                    }
                }

                if send_progress >= bytes.len() {
                    let released = send_buf.take().unwrap();
                    if idle_buf.is_none() {
                        idle_buf = Some(released);
                    }
                    send_progress = 0;
                }
            }
        } else {
            if let Some(released) = send_buf.take() {
                if idle_buf.is_none() {
                    idle_buf = Some(released);
                }
            }
            send_progress = 0;
        }

        // DMA completion: azonnal újraindítjuk a mintavételt a másik (vagy szükség esetén felszabadított) pufferrel.
        if dma_transfer.as_ref().map_or(false, |t| t.is_done()) {
            let transfer = dma_transfer.take().unwrap();
            let (ch, adc_read_target, filled_buf) = transfer.wait();
            let mut filled_slot = Some(filled_buf);

            let next_dma_buf = if let Some(buf) = idle_buf.take() {
                buf
            } else if let Some(in_flight) = send_buf.take() {
                // USB lemaradás esetén a részben küldött régi blokkot eldobjuk,
                // így az ADC soha nem áll meg.
                send_progress = 0;
                in_flight
            } else {
                filled_slot.take().unwrap()
            };

            if is_streaming {
                if let Some(new_send) = filled_slot.take() {
                    if let Some(old_send) = send_buf.replace(new_send) {
                        if idle_buf.is_none() {
                            idle_buf = Some(old_send);
                        }
                    }
                    send_progress = 0;
                }
            } else if let Some(released) = filled_slot.take() {
                if idle_buf.is_none() {
                    idle_buf = Some(released);
                }
            }

            dma_transfer = Some(
                single_buffer::Config::new(ch, adc_read_target, next_dma_buf).start()
            );
        }
    }
}

/// Program metadata for `picotool info`
#[link_section = ".bi_entries"]
#[used]
pub static PICOTOOL_ENTRIES: [hal::binary_info::EntryAddr; 5] = [
    hal::binary_info::rp_cargo_bin_name!(),
    hal::binary_info::rp_cargo_version!(),
    hal::binary_info::rp_program_description!(c"USB Serial Example"),
    hal::binary_info::rp_cargo_homepage_url!(),
    hal::binary_info::rp_program_build_attribute!(),
];



