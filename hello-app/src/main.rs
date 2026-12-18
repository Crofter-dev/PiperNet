use wstd::http::{Body, Error, Request, Response};

#[wstd::http_server]
async fn main(req: Request<Body>) -> Result<Response<Body>, Error> {
    let text = match req.uri().path() {
        "/" => "hello from pied_piper\n".to_string(),
        path => format!("you asked for {path}\n"),
    };
    Ok(Response::new(text.into()))
}
