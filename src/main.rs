//! emmet-ls-rs: an Emmet (https://emmet.io/) language server built on
//! async-lsp, speaking LSP over stdio.
//!
//! References:
//! - https://github.com/olrtg/emmet-language-server
//! - https://github.com/oxalica/async-lsp

use async_lsp::client_monitor::ClientProcessMonitorLayer;
use async_lsp::concurrency::ConcurrencyLayer;
use async_lsp::panic::CatchUnwindLayer;
use async_lsp::server::LifecycleLayer;
use emmet_ls_rs::server;
use tower::ServiceBuilder;

#[tokio::main(flavor = "current_thread")]
async fn main() {
    // The `EMMET_LS_LOG` environment variable enables warnings on stderr
    // (never stdout — that's the LSP channel).
    let (server, _client) = async_lsp::MainLoop::new_server(|_client| {
        ServiceBuilder::new()
            .layer(LifecycleLayer::default())
            .layer(CatchUnwindLayer::default())
            .layer(ConcurrencyLayer::default())
            .layer(ClientProcessMonitorLayer::new(_client))
            .service(server::new_router())
    });

    // Prefer truly asynchronous piped stdin/stdout without blocking tasks.
    #[cfg(unix)]
    let (stdin, stdout) = (
        async_lsp::stdio::PipeStdin::lock_tokio().expect("stdin is not a pipe"),
        async_lsp::stdio::PipeStdout::lock_tokio().expect("stdout is not a pipe"),
    );
    // Fallback to spawn blocking read/write otherwise.
    #[cfg(not(unix))]
    let (stdin, stdout) = (
        tokio_util::compat::TokioAsyncReadCompatExt::compat(tokio::io::stdin()),
        tokio_util::compat::TokioAsyncWriteCompatExt::compat_write(tokio::io::stdout()),
    );

    server.run_buffered(stdin, stdout).await.expect("main loop");
}
