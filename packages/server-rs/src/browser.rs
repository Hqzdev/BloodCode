//! Rune preview transport v1. A grant names one connection and loopback ports only.
use super::*;
use axum::extract::ws::{Message, WebSocket, WebSocketUpgrade};
use store::*;
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::TcpStream,
    sync::mpsc,
};
type Grants = HashMap<(String, u16), i64>;
#[derive(Default)]
pub struct Registry(Mutex<Grants>);
pub fn handle(a: &App, op: &str, v: &V) -> Result<V> {
    let id = key(v, "connectionID")?;
    ensure!(id.len() <= 256, "Invalid connection");
    match op {
        "token" => {
            ensure!(v["protocol"] == 1, "Expected protocol 1");
            let ticket = a.tickets.issue("preview", 30, json!(id))?;
            Ok(
                json!({"ticket":ticket,"expiresIn":30,"protocol":1,"path":"/api/experimental/browser/tunnel"}),
            )
        }
        "grant" => {
            let t = &v["target"];
            ensure!(
                matches!(t["host"].as_str(), Some("localhost" | "127.0.0.1")),
                "Native preview is loopback-only"
            );
            let mut ports = vec![t["port"].clone()];
            if let Some(list) = v["ports"].as_array() {
                ports.extend(list.iter().cloned())
            }
            ensure!(ports.len() <= 16, "Too many ports");
            let ports = ports
                .iter()
                .map(|p| {
                    p.as_u64()
                        .filter(|p| (1024..=65535).contains(p))
                        .context("Expected an unprivileged preview port")
                })
                .collect::<Result<Vec<_>>>()?;
            let mut grants = a.browser.0.lock().unwrap();
            grants.retain(|_, t| *t > now());
            ensure!(grants.len() <= 1024, "Too many grants");
            for port in ports {
                ensure!(
                    a.info["urls"][0] != format!("http://127.0.0.1:{port}"),
                    "Server port is reserved"
                );
                grants.insert((id.clone(), port as u16), now() + 600000);
            }
            Ok(V::Null)
        }
        _ => bail!("Unsupported preview request"),
    }
}
pub async fn connect(State(a): State<Shared>, h: HeaderMap, ws: WebSocketUpgrade) -> Response {
    let header = |k: &str| {
        h.get(k)
            .and_then(|v| v.to_str().ok())
            .unwrap_or("")
            .to_owned()
    };
    let id = header("x-opencode-browser-connection");
    if h.contains_key("origin")
        || header("x-opencode-browser-protocol") != "1"
        || a.tickets
            .check("preview", &header("x-opencode-browser-ticket"), true)
            != Some(json!(id))
    {
        return StatusCode::UNAUTHORIZED.into_response();
    }
    ws.max_message_size(65546).on_upgrade(move |ws| async move {
        let _ = serve(a, id, ws).await;
    })
}
fn frame(kind: u8, id: u32, data: &[u8]) -> Bytes {
    [
        &[1, kind][..],
        &id.to_be_bytes(),
        &(data.len() as u32).to_be_bytes(),
        data,
    ]
    .concat()
    .into()
}
async fn stream(
    port: u16,
    id: u32,
    mut credit: usize,
    out: mpsc::Sender<Bytes>,
    mut input: mpsc::Receiver<(u8, Bytes)>,
) -> Result<()> {
    let mut tcp = tokio::time::timeout(
        Duration::from_secs(3),
        TcpStream::connect(("127.0.0.1", port)),
    )
    .await??;
    out.send(frame(2, id, &262144u32.to_be_bytes())).await?;
    let mut buf = [0; 16384];
    let mut sent = false;
    let mut received = false;
    while !(sent && received) {
        let size = buf.len().min(credit);
        tokio::select! {
            n=tcp.read(&mut buf[..size]),if size>0&&!sent=>{
                let n=n?;credit-=n;
                sent=n==0;
                out.send(frame(if sent{5}else{3},id,&buf[..n])).await?;
            }
            msg=input.recv()=>match msg{
                Some((3,b)) if !received&&!b.is_empty()=>{
                    tcp.write_all(&b).await?;
                    out.send(frame(4,id,&(b.len() as u32).to_be_bytes())).await?;
                }
                Some((4,b)) if b.len()==4=>{credit+=u32::from_be_bytes(b[..].try_into()?) as usize;ensure!(credit<=4194304,"Invalid window")}
                Some((5,_))=>{tcp.shutdown().await?;received=true}
                _=>break
            }
        }
    }
    Ok(())
}
async fn serve(a: Shared, connection: String, mut ws: WebSocket) -> Result<()> {
    let (out, mut rx) = mpsc::channel(64);
    let mut streams = HashMap::<u32, mpsc::Sender<(u8, Bytes)>>::new();
    let mut jobs = tokio::task::JoinSet::new();
    loop {
        tokio::select! {
            _=a.stop.cancelled()=>break,
            Some(Ok(id))=jobs.join_next(),if !jobs.is_empty()=>{streams.remove(&id);}
            Some(b)=rx.recv()=>ws.send(Message::Binary(b)).await?,
            message=ws.recv()=>{
                let b=match message{Some(Ok(Message::Binary(b)))=>b,Some(Ok(Message::Ping(_)|Message::Pong(_)))=>continue,_=>break};
                ensure!(b.len()>=10&&b[0]==1&&u32::from_be_bytes(b[6..10].try_into()?) as usize==b.len()-10,"Invalid preview frame");
                let id=u32::from_be_bytes(b[2..6].try_into()?);let body=b.slice(10..);
                match b[1]{
                    7 if id==0&&body.len()==8=>ws.send(Message::Binary(frame(8,0,&body))).await?,
                    9=>break,
                    1 if id!=0&&body.len()>=7=>{
                        let port=u16::from_be_bytes(body[..2].try_into()?);
                        let window=u32::from_be_bytes(body[2..6].try_into()?) as usize;
                        let grant=a.browser.0.lock().unwrap().get(&(connection.clone(),port)).is_some_and(|t|*t>now());
                        if !grant||!matches!(&body[6..],b"localhost"|b"127.0.0.1"){
                            ws.send(Message::Binary(frame(6,id,&[0,2]))).await?;continue
                        }
                        ensure!(streams.len()<32&&!streams.contains_key(&id)&&(1..=4194304).contains(&window),"Invalid stream");
                        let (tx,input)=mpsc::channel(16);streams.insert(id,tx);let out=out.clone();
                        jobs.spawn(async move{
                            if stream(port,id,window,out.clone(),input).await.is_err(){let _=out.send(frame(6,id,&[0,1])).await;}
                            id
                        });
                    }
                    6=>{streams.remove(&id);}
                    kind @ (3..=5)=>if let Some(tx)=streams.get(&id)&&tx.try_send((kind,body)).is_err(){
                        streams.remove(&id);ws.send(Message::Binary(frame(6,id,&[0,3]))).await?
                    }
                    _=>{}
                }
            }
        }
    }
    Ok(())
}
