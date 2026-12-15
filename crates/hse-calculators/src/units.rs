//! Typed units (plan A7): a dimensioned value never crosses the API as a bare `f64`.
//!
//! ```
//! use hse_calculators::units::{Length, Mass, Temperature};
//! let load = Mass::lb(2_000.0);
//! assert_eq!((load.to_kg() * 1000.0).round() / 1000.0, 907.185);
//! assert!(Length::ft(6.0) < Length::m(1.83));
//! assert_eq!(Temperature::fahrenheit(212.0).to_c(), 100.0);
//! ```
//!
//! Each value keeps the unit it was given and converts only when another unit is
//! asked for, so `Length::cm(x).to_cm()` is exactly `x` (the conformance test
//! relies on this). Comparisons and arithmetic work across units; equality across
//! units allows a relative 1e-12, since unit factors are not exact in binary.
//!
//! With the `serde` feature a value serialises as `{"value": 6.0, "unit": "ft"}`.
use core::cmp::Ordering;
use core::fmt;
use core::ops::{Add, Div, Mul, Sub};

macro_rules! linear {
    (
        $(#[$doc:meta])* $name:ident, $unit:ident, si = $si:ident,
        [$( $(#[$udoc:meta])* $u:ident = $factor:expr, $sym:literal, $ctor:ident, $to:ident );+ $(;)?]
    ) => {
        #[doc = concat!("Unit of [`", stringify!($name), "`].")]
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
        #[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
        pub enum $unit {
            $( $(#[$udoc])* #[cfg_attr(feature = "serde", serde(rename = $sym))] $u ),+
        }

        impl $unit {
            /// Size of one of this unit in the SI unit.
            #[must_use]
            pub const fn factor(self) -> f64 {
                match self { $( Self::$u => $factor ),+ }
            }
            /// Symbol, e.g. `kg`.
            #[must_use]
            pub const fn symbol(self) -> &'static str {
                match self { $( Self::$u => $sym ),+ }
            }
        }

        $(#[$doc])*
        #[derive(Debug, Clone, Copy)]
        #[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
        pub struct $name {
            value: f64,
            unit: $unit,
        }

        impl $name {
            /// A value in a unit.
            #[must_use]
            pub const fn new(value: f64, unit: $unit) -> Self {
                Self { value, unit }
            }
            $(
                #[doc = concat!("A value in ", $sym, ".")]
                #[must_use]
                pub const fn $ctor(value: f64) -> Self {
                    Self { value, unit: $unit::$u }
                }
                #[doc = concat!("The value in ", $sym, ".")]
                #[must_use]
                pub fn $to(self) -> f64 {
                    self.in_unit($unit::$u)
                }
            )+
            /// The value in `unit` (exact when it is the unit it was given in).
            #[must_use]
            pub fn in_unit(self, unit: $unit) -> f64 {
                if unit == self.unit { self.value } else { self.value * self.unit.factor() / unit.factor() }
            }
            /// The number as given.
            #[must_use]
            pub const fn value(self) -> f64 {
                self.value
            }
            /// The unit it was given in.
            #[must_use]
            pub const fn unit(self) -> $unit {
                self.unit
            }
            /// The same quantity expressed in `unit`.
            #[must_use]
            pub fn to(self, unit: $unit) -> Self {
                Self { value: self.in_unit(unit), unit }
            }
            /// The value in the SI unit.
            #[must_use]
            pub fn si(self) -> f64 {
                self.in_unit(Self::SI_UNIT)
            }
            /// The larger of two.
            #[must_use]
            pub fn max(self, other: Self) -> Self {
                if other > self { other } else { self }
            }
            /// Round to `places` decimals in the unit it is held in (ties to even, as the crate rounds).
            #[must_use]
            pub fn round(self, places: usize) -> Self {
                Self { value: crate::util::round_to(self.value, places), unit: self.unit }
            }
            /// Unit the arithmetic and [`Self::si`] use.
            pub const SI_UNIT: $unit = $unit::$si;
        }

        /// Zero in the SI unit.
        impl Default for $name {
            fn default() -> Self {
                Self { value: 0.0, unit: Self::SI_UNIT }
            }
        }
        /// Exact in the same unit; across units, equal to a relative 1e-12 (unit factors are
        /// not exact in binary: 12 in is 0.30479999999999996 m).
        impl PartialEq for $name {
            fn eq(&self, o: &Self) -> bool {
                if self.unit == o.unit {
                    self.value == o.value
                } else {
                    let (a, b) = (self.si(), o.si());
                    a == b || (a - b).abs() <= 1e-12 * a.abs().max(b.abs())
                }
            }
        }
        impl PartialOrd for $name {
            fn partial_cmp(&self, o: &Self) -> Option<Ordering> {
                if self.unit == o.unit { self.value.partial_cmp(&o.value) } else { self.si().partial_cmp(&o.si()) }
            }
        }
        /// Sum in the left operand's unit.
        impl Add for $name {
            type Output = Self;
            fn add(self, o: Self) -> Self {
                Self { value: self.value + o.in_unit(self.unit), unit: self.unit }
            }
        }
        /// Difference in the left operand's unit.
        impl Sub for $name {
            type Output = Self;
            fn sub(self, o: Self) -> Self {
                Self { value: self.value - o.in_unit(self.unit), unit: self.unit }
            }
        }
        impl Mul<f64> for $name {
            type Output = Self;
            fn mul(self, k: f64) -> Self {
                Self { value: self.value * k, unit: self.unit }
            }
        }
        impl Div<f64> for $name {
            type Output = Self;
            fn div(self, k: f64) -> Self {
                Self { value: self.value / k, unit: self.unit }
            }
        }
        /// Ratio of two quantities (dimensionless).
        impl Div for $name {
            type Output = f64;
            fn div(self, o: Self) -> f64 {
                self.value / o.in_unit(self.unit)
            }
        }
        impl fmt::Display for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                match f.precision() {
                    Some(p) => write!(f, "{:.*} {}", p, self.value, self.unit.symbol()),
                    None => write!(f, "{} {}", self.value, self.unit.symbol()),
                }
            }
        }
    };
}

linear!(
    /// A mass (SI unit kg).
    Mass, MassUnit, si = Kilogram,
    [
        /// kilogram
        Kilogram = 1.0, "kg", kg, to_kg;
        /// tonne (1000 kg)
        Tonne = 1000.0, "t", tonnes, to_tonnes;
        /// pound (avoirdupois, 0.45359237 kg exactly)
        Pound = 0.453_592_37, "lb", lb, to_lb;
        /// US short ton (2000 lb)
        ShortTon = 907.184_74, "short ton", short_tons, to_short_tons;
    ]
);

linear!(
    /// A length (SI unit m).
    Length, LengthUnit, si = Metre,
    [
        /// metre
        Metre = 1.0, "m", m, to_m;
        /// kilometre
        Kilometre = 1000.0, "km", km, to_km;
        /// international mile (1609.344 m exactly)
        Mile = 1609.344, "mi", miles, to_miles;
        /// centimetre
        Centimetre = 0.01, "cm", cm, to_cm;
        /// millimetre
        Millimetre = 0.001, "mm", mm, to_mm;
        /// international foot (0.3048 m exactly)
        Foot = 0.3048, "ft", ft, to_ft;
        /// inch (0.0254 m exactly)
        Inch = 0.0254, "in", inches, to_inches;
    ]
);

linear!(
    /// An area (SI unit m²).
    Area, AreaUnit, si = SquareMetre,
    [
        /// square metre
        SquareMetre = 1.0, "m2", m2, to_m2;
        /// square foot
        SquareFoot = 0.092_903_04, "ft2", ft2, to_ft2;
    ]
);

linear!(
    /// A pressure (SI-derived unit kPa).
    Pressure, PressureUnit, si = Kilopascal,
    [
        /// kilopascal
        Kilopascal = 1.0, "kPa", kpa, to_kpa;
        /// bar (100 kPa)
        Bar = 100.0, "bar", bar, to_bar;
        /// standard atmosphere (101.325 kPa)
        Atmosphere = 101.325, "atm", atm, to_atm;
        /// pound-force per square inch
        Psi = 6.894_757_293_168_361, "psi", psi, to_psi;
    ]
);

linear!(
    /// A temperature difference, such as a clothing adjustment (SI unit K, the same size as °C).
    TemperatureDifference, TemperatureDifferenceUnit, si = Kelvin,
    [
        /// kelvin or degree Celsius of difference
        Kelvin = 1.0, "K", kelvin, to_kelvin;
        /// degree Fahrenheit of difference (5/9 K)
        FahrenheitDegree = 5.0 / 9.0, "°F diff", fahrenheit_degrees, to_fahrenheit_degrees;
    ]
);

/// Scale of a [`Temperature`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub enum TemperatureUnit {
    /// degree Celsius
    #[cfg_attr(feature = "serde", serde(rename = "C"))]
    Celsius,
    /// degree Fahrenheit
    #[cfg_attr(feature = "serde", serde(rename = "F"))]
    Fahrenheit,
    /// kelvin
    #[cfg_attr(feature = "serde", serde(rename = "K"))]
    Kelvin,
}

impl TemperatureUnit {
    /// Symbol, e.g. `°C`.
    #[must_use]
    pub const fn symbol(self) -> &'static str {
        match self {
            Self::Celsius => "°C",
            Self::Fahrenheit => "°F",
            Self::Kelvin => "K",
        }
    }
}

/// A temperature (a point on a scale; differences are [`TemperatureDifference`]).
#[derive(Debug, Clone, Copy)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct Temperature {
    value: f64,
    unit: TemperatureUnit,
}

impl Temperature {
    /// A temperature on a scale.
    #[must_use]
    pub const fn new(value: f64, unit: TemperatureUnit) -> Self {
        Self { value, unit }
    }
    /// °C.
    #[must_use]
    pub const fn celsius(value: f64) -> Self {
        Self {
            value,
            unit: TemperatureUnit::Celsius,
        }
    }
    /// °F.
    #[must_use]
    pub const fn fahrenheit(value: f64) -> Self {
        Self {
            value,
            unit: TemperatureUnit::Fahrenheit,
        }
    }
    /// K.
    #[must_use]
    pub const fn kelvin(value: f64) -> Self {
        Self {
            value,
            unit: TemperatureUnit::Kelvin,
        }
    }
    /// The number as given.
    #[must_use]
    pub const fn value(self) -> f64 {
        self.value
    }
    /// The scale it was given on.
    #[must_use]
    pub const fn unit(self) -> TemperatureUnit {
        self.unit
    }
    /// In °C (exact when given in °C).
    #[must_use]
    pub fn to_c(self) -> f64 {
        match self.unit {
            TemperatureUnit::Celsius => self.value,
            TemperatureUnit::Fahrenheit => (self.value - 32.0) * 5.0 / 9.0,
            TemperatureUnit::Kelvin => self.value - 273.15,
        }
    }
    /// In °F (exact when given in °F).
    #[must_use]
    pub fn to_f(self) -> f64 {
        match self.unit {
            TemperatureUnit::Fahrenheit => self.value,
            _ => self.to_c() * 9.0 / 5.0 + 32.0,
        }
    }
    /// In K (exact when given in K).
    #[must_use]
    pub fn to_k(self) -> f64 {
        match self.unit {
            TemperatureUnit::Kelvin => self.value,
            _ => self.to_c() + 273.15,
        }
    }
    /// The value on `unit`.
    #[must_use]
    pub fn in_unit(self, unit: TemperatureUnit) -> f64 {
        match unit {
            TemperatureUnit::Celsius => self.to_c(),
            TemperatureUnit::Fahrenheit => self.to_f(),
            TemperatureUnit::Kelvin => self.to_k(),
        }
    }
    /// The same temperature on `unit`.
    #[must_use]
    pub fn to(self, unit: TemperatureUnit) -> Self {
        Self {
            value: self.in_unit(unit),
            unit,
        }
    }
    /// Round to `places` decimals on the scale it is held on.
    #[must_use]
    pub fn round(self, places: usize) -> Self {
        Self {
            value: crate::util::round_to(self.value, places),
            unit: self.unit,
        }
    }
}

/// Exact on the same scale; across scales, equal to a relative 1e-12 in kelvin.
impl PartialEq for Temperature {
    fn eq(&self, o: &Self) -> bool {
        if self.unit == o.unit {
            self.value == o.value
        } else {
            let (a, b) = (self.to_k(), o.to_k());
            a == b || (a - b).abs() <= 1e-12 * a.abs().max(b.abs())
        }
    }
}
impl PartialOrd for Temperature {
    fn partial_cmp(&self, o: &Self) -> Option<Ordering> {
        if self.unit == o.unit {
            self.value.partial_cmp(&o.value)
        } else {
            self.to_k().partial_cmp(&o.to_k())
        }
    }
}
/// A temperature raised by a difference, on the temperature's scale.
impl Add<TemperatureDifference> for Temperature {
    type Output = Self;
    fn add(self, d: TemperatureDifference) -> Self {
        let delta = match self.unit {
            TemperatureUnit::Fahrenheit => d.to_fahrenheit_degrees(),
            _ => d.to_kelvin(),
        };
        Self {
            value: self.value + delta,
            unit: self.unit,
        }
    }
}
/// The difference between two temperatures.
impl Sub for Temperature {
    type Output = TemperatureDifference;
    fn sub(self, o: Self) -> TemperatureDifference {
        match self.unit {
            TemperatureUnit::Fahrenheit => {
                TemperatureDifference::fahrenheit_degrees(self.value - o.to_f())
            }
            _ => TemperatureDifference::kelvin(self.to_k() - o.to_k()),
        }
    }
}
impl fmt::Display for Temperature {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match f.precision() {
            Some(p) => write!(f, "{:.*} {}", p, self.value, self.unit.symbol()),
            None => write!(f, "{} {}", self.value, self.unit.symbol()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exact_in_the_unit_given() {
        for x in [0.29_f64, 25.0, 63.5, 1e-9, 175.3] {
            assert_eq!(Length::cm(x).to_cm(), x);
            assert_eq!(Mass::lb(x).to_lb(), x);
            assert_eq!(Temperature::fahrenheit(x).to_f(), x);
        }
    }

    #[test]
    fn definitions() {
        assert_eq!(Length::ft(1.0).to_m(), 0.3048);
        assert_eq!(Length::inches(12.0), Length::ft(1.0));
        assert_eq!(Mass::lb(1.0).to_kg(), 0.453_592_37);
        assert!((Mass::short_tons(1.0).to_lb() - 2000.0).abs() < 1e-9);
        assert!((Area::ft2(1.0).to_m2() - Length::ft(1.0).to_m().powi(2)).abs() < 1e-15);
        assert_eq!(Pressure::atm(1.0).to_kpa(), 101.325);
        assert!((Pressure::psi(14.695_948_775_5).to_kpa() - 101.325).abs() < 1e-6);
        assert_eq!(Temperature::fahrenheit(32.0).to_c(), 0.0);
        assert_eq!(Temperature::celsius(100.0).to_f(), 212.0);
        assert_eq!(Temperature::kelvin(273.15).to_c(), 0.0);
        assert!((Temperature::celsius(-40.0).to_f() + 40.0).abs() < 1e-12);
    }

    #[test]
    fn mixed_unit_arithmetic_and_order() {
        let a = Length::m(1.0) + Length::cm(50.0);
        assert_eq!((a.unit(), a.value()), (LengthUnit::Metre, 1.5));
        assert!(Length::ft(6.0) < Length::m(1.83) && Length::ft(6.0) > Length::m(1.82));
        assert_eq!(Length::m(3.0) / Length::cm(150.0), 2.0);
        assert_eq!(Length::m(2.0).max(Length::ft(7.0)), Length::ft(7.0));
        assert_eq!(Mass::tonnes(1.5), Mass::kg(1500.0));
        // a difference of 9 °F is 5 K
        assert!((TemperatureDifference::fahrenheit_degrees(9.0).to_kelvin() - 5.0).abs() < 1e-12);
        let t = Temperature::fahrenheit(90.0) + TemperatureDifference::kelvin(5.0);
        assert!((t.to_f() - 99.0).abs() < 1e-12);
        assert!(
            (Temperature::celsius(30.0) - Temperature::celsius(25.0)).to_kelvin() - 5.0 < 1e-12
        );
        assert!(Temperature::fahrenheit(100.0) > Temperature::celsius(37.0));
    }

    #[test]
    fn display() {
        assert_eq!(Length::ft(6.0).to_string(), "6 ft");
        assert_eq!(format!("{:.1}", Temperature::celsius(31.25)), "31.2 °C");
        assert_eq!(
            format!("{:.2}", Mass::lb(2000.0).to(MassUnit::Kilogram)),
            "907.18 kg"
        );
    }
}
