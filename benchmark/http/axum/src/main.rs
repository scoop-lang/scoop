use axum::{
    Json, Router,
    body::Bytes,
    extract::State,
    http::{HeaderValue, header},
    response::{IntoResponse, Response},
    routing::{get, post},
};
use serde::Serialize;

const DATE: &str = "Thu, 01 Jan 2026 00:00:00 GMT";
const BINARY_TYPE: &str = "application/octet-stream";

#[derive(Clone)]
struct Replies {
    small: Bytes,
    large: Bytes,
}

#[derive(Serialize)]
struct Message {
    message: &'static str,
    id: i32,
    ok: bool,
}

fn with_date(mut response: Response) -> Response {
    response
        .headers_mut()
        .insert(header::DATE, HeaderValue::from_static(DATE));
    response
}

fn bytes(body: Bytes, content_type: &'static str) -> Response {
    with_date(([(header::CONTENT_TYPE, content_type)], body).into_response())
}

async fn plaintext() -> Response {
    bytes(
        Bytes::from_static(b"Hello, World!"),
        "text/plain; charset=utf-8",
    )
}

async fn small(State(replies): State<Replies>) -> Response {
    bytes(replies.small, BINARY_TYPE)
}

async fn large(State(replies): State<Replies>) -> Response {
    bytes(replies.large, BINARY_TYPE)
}

async fn json() -> Response {
    with_date(
        Json(Message {
            message: "Hello, World!",
            id: 42,
            ok: true,
        })
        .into_response(),
    )
}

async fn echo(body: Bytes) -> Response {
    bytes(body, BINARY_TYPE)
}

fn main() {
    let args: Vec<_> = std::env::args().collect();
    let workers: usize = args[1].parse().expect("workers must be a positive integer");
    assert!(workers > 0);
    let address = format!("127.0.0.1:{}", args[2]);
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(workers)
        .max_blocking_threads(1)
        .enable_all()
        .build()
        .expect("create Tokio runtime");
    runtime.block_on(async {
        let router = Router::new()
            .route("/plaintext", get(plaintext))
            .route("/small", get(small))
            .route("/large", get(large))
            .route("/json", get(json))
            .route("/echo", post(echo))
            .with_state(Replies {
                small: Bytes::from(vec![b'x'; 1024]),
                large: Bytes::from(vec![b'x'; 65536]),
            });
        let listener = tokio::net::TcpListener::bind(address)
            .await
            .expect("bind listener");
        println!("READY");
        axum::serve(listener, router).await.expect("serve HTTP");
    });
}
