//! Enttec DMX USB Pro / Mk2 framing protocol.

pub mod protocol;

pub use protocol::{
    END_DELIMITER, EnttecDecodeError, FTDI_PID, FTDI_VID, LABEL_GET_SERIAL,
    LABEL_GET_WIDGET_PARAMS, LABEL_SEND_DMX_PORT1, LABEL_SEND_DMX_PORT2, START_DELIMITER,
    decode_frame, encode_dmx_frame, encode_frame,
};
