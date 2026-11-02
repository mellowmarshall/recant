//! Reference implementations of the shared workload suite (#21).
//!
//! Every kernel here is the plain, sequential definition of a standard
//! algorithm, checked against its published test vectors. These are the
//! golden models: the CMOS baseline (#22), the engine-array model (#35), the
//! Recant-Core model (#36) and the compiler (#1, #4) are all compared against
//! them. Speed is not a goal; clarity and exactness are.

pub mod aes128;
pub mod chacha20;
pub mod crc32;
pub mod sha256;
