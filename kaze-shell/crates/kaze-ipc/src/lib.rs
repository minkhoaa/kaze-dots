#![deny(clippy::unwrap_used)]

pub mod cli;
pub mod ipc_arg_parse;
pub mod ipc_client;
pub mod ipc_invocation_context;
pub mod ipc_poll_source;
pub mod ipc_service;
pub mod pixel_stream_client;
pub mod pixel_stream_service;

pub use cli::{
    build_cli_action, find_msg_command, render_args_spec, render_help, run_cli, validate_command,
    CliAction, CommandSpec, FlagSpec, PositionalSpec, MSG_CMD,
};
pub use ipc_arg_parse::{
    parse_normalized_or_percent, parse_normalized_or_percent_default, split_words,
};
pub use ipc_client::{
    resolve_socket_path, safe_runtime_dir, IpcClient, IpcClientError, CALLER_CWD_SEPARATOR,
    DEFAULT_IPC_TIMEOUT, HOOK_DEPTH_SEPARATOR, MAX_IPC_RESPONSE_BYTES,
};
pub use ipc_invocation_context::IpcInvocationContext;
pub use ipc_poll_source::IpcPollSource;
pub use ipc_service::{
    defer_current_reply, HandlerInfo, InvocationScope, IpcActionEditorVisibility,
    IpcHandlerOptions, IpcService,
};
pub use pixel_stream_client::{PixelFrame, PixelStreamClient};
pub use pixel_stream_service::{PixelStreamClientId, PixelStreamService};
