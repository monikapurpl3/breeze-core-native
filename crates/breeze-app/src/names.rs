//! A name for a phone, for the server's list: so that a household does not end
//! up with five called "Breeze". It says nothing about the phone, and is not
//! what tells it from others.

const WORDS: [&str; 40] = [
    "Breeze",
    "Mistral",
    "Zephyr",
    "Chinook",
    "Sirocco",
    "Monsoon",
    "Draft",
    "Gust",
    "Squall",
    "Flurry",
    "Frost",
    "Glacier",
    "Tundra",
    "Blizzard",
    "Icicle",
    "Permafrost",
    "Chill",
    "Cooler",
    "Radiator",
    "Condenser",
    "Compressor",
    "Evaporator",
    "Thermostat",
    "Refrigerant",
    "Vent",
    "Duct",
    "Damper",
    "Louvre",
    "Plenum",
    "Airflow",
    "Downdraft",
    "Updraft",
    "Crosswind",
    "Trade Wind",
    "Aurora",
    "Alpine",
    "Arctic",
    "Boreal",
    "Nimbus",
    "Cirrus",
];

/// `Sirocco-4820937`.
pub fn suggest() -> String {
    let mut b = [0u8; 8];
    getrandom::fill(&mut b).expect("the system's random source");
    let n = u64::from_le_bytes(b);
    let word = WORDS[(n % WORDS.len() as u64) as usize];
    format!("{word}-{:07}", (n >> 8) % 10_000_000)
}
