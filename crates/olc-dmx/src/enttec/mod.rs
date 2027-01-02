//! Enttec DMX USB Pro / Mk2 framing protocol and output adapter.

pub mod discovery;
pub mod manager;
pub mod protocol;
pub mod transport;

pub use discovery::{discover_enttec_ports, parse_hex_usb_id};
pub use manager::{
    EnttecEvent, EnttecPortManager, EnttecPortStatus, ManagedEnttecOutput, SerialOpener,
};
pub use protocol::{
    END_DELIMITER, EnttecDecodeError, FTDI_PID, FTDI_VID, LABEL_GET_SERIAL,
    LABEL_GET_WIDGET_PARAMS, LABEL_MK2_API2_KEY, LABEL_MK2_PORT_ASSIGN, LABEL_SEND_DMX_PORT1,
    LABEL_SEND_DMX_PORT2, MK2_API2_KEY_PAYLOAD, MK2_PORT_ASSIGN_BOTH_OUT, START_DELIMITER,
    decode_frame, encode_dmx_frame, encode_frame, encode_mk2_api2_init,
};
pub use transport::{
    EnttecOutput, EnttecPortInfo, SharedSerialWriter, open_enttec_serial, resolve_port_name,
};
