//! Real estate: typed facts of an ad (rooms, area, floor…) and, later, price statistics built on them.
//! Nothing here touches the network or the GUI; sources hand over their own parameters and get facts back.
pub mod assess;
pub mod facts;
pub mod labels;
pub mod metrics;
pub mod overview;
pub mod photos;
pub mod reference;
mod words;

pub use assess::{Ad, Assessment, Gap, Outcome, Pool, Position, Step};
pub use facts::{Deal, Facts, Property, PARSER_VERSION};
