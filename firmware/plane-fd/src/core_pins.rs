//! [`CorePins`]: PRESS_TRIG, EXP_RSTN, the VIN_SNS ADC and the MCU's
//! own temperature sensor.
//!
//! PRESS_TRIG is the press deadline (docs/press-deadline-line.md): the
//! plane logic toggles it from the task that owns the press and never
//! otherwise, so a hung firmware loses PRESS_EN after about a second
//! and every photoMOS goes dark. Nothing here may toggle it on its own,
//! which is why there is no timer and no DMA on this pin.

use embassy_stm32::adc::{Adc, SampleTime, Temperature, VrefInt};
use embassy_stm32::gpio::{Level, Output, OutputOpenDrain, Speed};
use embassy_stm32::peripherals::ADC1;
use embassy_time::{Duration, block_for};
use plane_logic::device::CorePins;

use crate::pins;

/// How long EXP_RSTN is held low on CTRL 0x4D. The TCA6424A needs
/// 4 ns (SCPS193D, reset timing; 600 ns is its time to reset). The next unit revision puts an RC on each /RESET (10k R30
/// with 10 nF or 100 nF, ADR 0005 decision 4): 5 ms is five time
/// constants even with 100 nF (firmware ADR 0002 decision 7g), and
/// harmless on units without it.
const EXP_RESET_MS: u64 = 5;

/// VIN_SNS divider: 220k over 10k, so the input is 23 times the pin.
const DIVIDER: u32 = 23;

/// ADC reference \[mV\]: the core's 3V3 rail (no VREF+ pin on the
/// LQFP-48 G070, VREF+ is tied to VDDA on the board).
const VREF_MV: u32 = 3300;

/// Full scale of a 12-bit conversion.
const FULL_SCALE: u32 = 4095;

/// Sampling time for the two internal channels, VSENSE (the temperature
/// sensor, ADC1 channel 12 on the G0) and VREFINT (channel 13).
///
/// 160.5 ADC cycles is 10.0 us on the 16 MHz HSI the ADC runs off
/// (`main.rs` sets `ADCSEL = HSI` and leaves `ADC_CCR.PRESC` at 1,
/// because the G0's ADC takes at most 35 MHz and SYSCLK is 64 MHz).
/// The STM32G070 datasheet's minimum sampling time for the temperature
/// sensor (t_S_temp) is 5 us and for VREFINT (t_S_vrefint) 4 us - those
/// two numbers are from the datasheet tables and are not in this repo,
/// so 160.5 cycles is picked as the longest setting the ADC has and
/// leaves 2x margin on the larger of the two.
const INTERNAL_SAMPLE: SampleTime = SampleTime::CYCLES160_5;

/// How long the temperature sensor needs after `ADC_CCR.TSEN` goes high
/// before a conversion means anything.
///
/// The G0 datasheet calls it t_START and gives tens of microseconds
/// (70 us in the tables, from knowledge - the datasheet is not in the
/// repo). This is paid once, in [`Pins::new`] at boot, so it is set
/// well above that rather than tuned.
const TEMP_START_US: u64 = 200;

// Factory calibration of the temperature sensor and of VREFINT. Each is
// one read-only halfword in the system memory's engineering bytes, a raw
// 12-bit ADC sample taken at VDDA = VREF+ = 3.0 V:
//
//   0x1FFF_75A8  TS_CAL1      VSENSE  at  30 C
//   0x1FFF_75CA  TS_CAL2      VSENSE  at 130 C
//   0x1FFF_75AA  VREFINT_CAL  VREFINT at  30 C
//
// Source: the STM32G0 reference manuals and datasheets (RM0454 for the
// G0x0 / this G070, RM0444 for the G0x1 / the G0B1 of the `link-fdcan`
// build, and DS12766) all list the same three addresses - the whole G0
// family shares them. 0x1FFF_75AA is confirmed against this build's own
// PAC: stm32-metapac 21.0.0 gives the STM32G070CB a `VREFINTCAL`
// peripheral at that address (and nothing at all for TS_CAL1 / TS_CAL2,
// which is why all three are read as plain aligned halfwords here).
/// TS_CAL1: VSENSE at 30 C, VDDA = 3.0 V.
const TS_CAL1_ADDR: *const u16 = 0x1FFF_75A8 as *const u16;
/// TS_CAL2: VSENSE at 130 C, VDDA = 3.0 V.
const TS_CAL2_ADDR: *const u16 = 0x1FFF_75CA as *const u16;
/// VREFINT_CAL: VREFINT at 30 C, VDDA = 3.0 V.
const VREFINT_CAL_ADDR: *const u16 = 0x1FFF_75AA as *const u16;

/// The temperature TS_CAL1 was measured at \[0.1 C\].
const TS_CAL1_DECI: i32 = 300;
/// The temperature TS_CAL2 was measured at \[0.1 C\].
const TS_CAL2_DECI: i32 = 1300;

/// The factory calibration, once it has been read and found usable.
#[derive(Copy, Clone)]
struct TempCal {
    /// TS_CAL1 \[raw LSB\].
    cal1: i32,
    /// TS_CAL2 \[raw LSB\].
    cal2: i32,
    /// VREFINT_CAL \[raw LSB\].
    vrefint: i32,
}

impl TempCal {
    /// Read the three words, or `None` when the part carries no usable
    /// calibration: an erased or unprogrammed halfword (0x0000 or
    /// 0xFFFF), or a pair whose slope is not positive, which would
    /// divide by zero or invert the scale.
    ///
    /// The one `unsafe` in this crate (see `main.rs`): three volatile
    /// halfword loads from read-only system memory, which is what the
    /// G0 offers instead of a PAC register.
    #[allow(unsafe_code)]
    fn read() -> Option<Self> {
        // SAFETY: read-only system memory, three aligned halfwords, at
        // addresses every STM32G0 has.
        let (cal1, cal2, vrefint) = unsafe {
            (
                core::ptr::read_volatile(TS_CAL1_ADDR),
                core::ptr::read_volatile(TS_CAL2_ADDR),
                core::ptr::read_volatile(VREFINT_CAL_ADDR),
            )
        };
        let programmed = |w: u16| w != 0 && w != 0xFFFF;
        if !programmed(cal1) || !programmed(cal2) || !programmed(vrefint) || cal2 <= cal1 {
            return None;
        }
        Some(TempCal {
            cal1: i32::from(cal1),
            cal2: i32::from(cal2),
            vrefint: i32::from(vrefint),
        })
    }

    /// Decidegrees from a VSENSE sample and a VREFINT sample of the same
    /// cycle.
    ///
    /// The calibration was taken at VDDA = 3.0 V and VSENSE is read
    /// against VDDA, so a sample taken at this board's 3.3 V nominal
    /// rail has to be scaled back to what 3.0 V would have given. The
    /// actual rail follows from VREFINT (which is a fixed voltage, so
    /// its code moves with VDDA):
    ///
    /// ```text
    ///   VDDA       = 3.0 V * VREFINT_CAL / VREFINT_DATA
    ///   TS_at_3V0  = TS_DATA * VREFINT_CAL / VREFINT_DATA
    ///   T [0.1 C]  = 300 + (1300 - 300) * (TS_at_3V0 - TS_CAL1)
    ///                      / (TS_CAL2 - TS_CAL1)
    /// ```
    ///
    /// which is the reference manual's own conversion (RM0454,
    /// "Calculating the actual temperature") in decidegrees instead of
    /// whole degrees, and in integers: there is no FPU on the M0+ and no
    /// soft float in this image.
    fn decidegrees(&self, ts_raw: u16, vrefint_raw: u16) -> i16 {
        let ts = i32::from(ts_raw);
        let vrefint = i32::from(vrefint_raw);
        // A VREFINT code only makes sense near VREFINT_CAL:
        // VREFINT_CAL / VREFINT_DATA is VDDA / 3.0 V, about 0.91 on this
        // 3.3 V board. Outside 0.7x-1.4x of VREFINT_CAL the code would
        // mean a rail below 2.2 V or above 4.3 V, which is a broken
        // reading and not a rail; fall back to the nominal 3.3 / 3.0
        // then - the same correction with the rail assumed instead of
        // measured.
        let scaled = if vrefint * 10 >= self.vrefint * 7 && vrefint * 10 <= self.vrefint * 14 {
            (ts * self.vrefint) / vrefint
        } else {
            (ts * 33) / 30
        };
        let span = TS_CAL2_DECI - TS_CAL1_DECI;
        let deci = TS_CAL1_DECI + (span * (scaled - self.cal1)) / (self.cal2 - self.cal1);
        // i16::MIN is the controller's "missing" code on the Modbus map,
        // so a reading never lands on it.
        deci.clamp(i32::from(i16::MIN) + 1, i32::from(i16::MAX)) as i16
    }
}

/// The core's own pins and sensors.
pub struct Pins {
    press_trig: Output<'static>,
    exp_rstn: OutputOpenDrain<'static>,
    adc: Adc<'static, ADC1>,
    vin_sns: embassy_stm32::Peri<'static, pins::VIN_SNS>,
    /// VSENSE, the MCU's own temperature sensor (channel 12).
    temp_ch: Temperature,
    /// VREFINT (channel 13), which is how the 3.0 V calibration is
    /// corrected for this board's rail.
    vrefint_ch: VrefInt,
    /// The factory calibration, read once at boot; `None` on a part
    /// whose engineering bytes are not programmed, and then there is no
    /// temperature reading at all.
    temp_cal: Option<TempCal>,
    /// What PRESS_TRIG is driving, so a toggle does not have to read
    /// the pin back.
    trig_level: bool,
}

/// What [`Pins::new`] needs out of [`crate::pins::CoreBoard`].
pub struct CorePinParts {
    /// PRESS_TRIG.
    pub press_trig: embassy_stm32::Peri<'static, pins::PRESS_TRIG>,
    /// EXP_RSTN.
    pub exp_rstn: embassy_stm32::Peri<'static, pins::EXP_RSTN>,
    /// VIN_SNS.
    pub vin_sns: embassy_stm32::Peri<'static, pins::VIN_SNS>,
    /// The ADC behind VIN_SNS.
    pub adc: embassy_stm32::Peri<'static, ADC1>,
}

impl Pins {
    /// Take the pins, with both outputs in their idle state: PRESS_TRIG
    /// low (no edge, so no press), EXP_RSTN released (the units' own
    /// pull-ups hold their expanders out of reset).
    pub fn new(parts: CorePinParts) -> Self {
        let press_trig = Output::new(parts.press_trig, Level::Low, Speed::Low);
        let exp_rstn = OutputOpenDrain::new(parts.exp_rstn, Level::High, Speed::Low);
        let adc = Adc::new(parts.adc);
        // TSEN and VREFEN stay on for the life of the image: both draw
        // microamps, and leaving them on is what keeps a temperature
        // read down to two conversions with no start-up wait in the
        // 50 ms plane cycle. `enable_vrefint` waits out VREFINT's own
        // 12 us settling; the sensor's t_START is waited out here.
        let temp_ch = adc.enable_temperature();
        let vrefint_ch = adc.enable_vrefint();
        block_for(Duration::from_micros(TEMP_START_US));
        Pins {
            press_trig,
            exp_rstn,
            adc,
            vin_sns: parts.vin_sns,
            temp_ch,
            vrefint_ch,
            temp_cal: TempCal::read(),
            trig_level: false,
        }
    }
}

impl CorePins for Pins {
    fn toggle_press_trigger(&mut self) {
        self.trig_level = !self.trig_level;
        self.press_trig.set_level(Level::from(self.trig_level));
    }

    fn pulse_expander_reset(&mut self) {
        self.exp_rstn.set_low();
        block_for(Duration::from_millis(EXP_RESET_MS));
        self.exp_rstn.set_high();
    }

    fn core_input_10mv(&mut self) -> Option<u16> {
        // 160.5 cycles: the divider's ~9.6k source impedance needs a
        // long sample to charge the 12-bit sampling capacitor.
        let raw = self
            .adc
            .blocking_read(&mut self.vin_sns, SampleTime::CYCLES160_5);
        // raw -> mV at the pin -> mV at the input -> 10 mV units, all
        // in integers: no FPU on the M0+ and no soft float in the
        // image.
        let tenmv = (u32::from(raw) * VREF_MV * DIVIDER) / (FULL_SCALE * 10);
        Some(tenmv.min(u32::from(u16::MAX)) as u16)
    }

    fn core_temperature_decidegrees(&mut self) -> Option<i16> {
        // No calibration, no reading: the plane then leaves STATUS 0x11
        // out of its block rather than sending a 0, which the
        // controller would publish as 0 C.
        let cal = self.temp_cal?;
        // Two 10 us samples per call, which the plane logic makes every
        // 10 ms tick next to the VIN_SNS read. 0.2 % of the tick, so
        // there is nothing to rate limit: the sensor is a log value and
        // nothing decides on it.
        let ts = self
            .adc
            .blocking_read(&mut self.temp_ch, INTERNAL_SAMPLE);
        let vrefint = self
            .adc
            .blocking_read(&mut self.vrefint_ch, INTERNAL_SAMPLE);
        Some(cal.decidegrees(ts, vrefint))
    }
}
