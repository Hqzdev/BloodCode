use super::*;
#[cfg(windows)]
use windows_sys::Win32::System::{
    ProcessStatus::{K32GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS_EX},
    Threading::GetCurrentProcess,
};
pub fn handle(a: &App, m: &str, p: &[&str], d: &str) -> Result<V> {
    match (m, p) {
        ("GET", ["location"]) => Ok(V::Array(
            a.locations
                .lock()
                .unwrap()
                .iter()
                .map(|s| json!({"directory":s}))
                .collect(),
        )),
        ("DELETE", ["location"]) => {
            files::release(a, d)?;
            a.locations.lock().unwrap().remove(d);
            Ok(V::Null)
        }
        ("POST", ["heap-dump"]) => {
            #[cfg(windows)]
            let (memory, peak, note) = {
                let mut counters = PROCESS_MEMORY_COUNTERS_EX::default();
                let size = std::mem::size_of_val(&counters) as u32;
                // The API accepts the extended struct cast to its documented base, with its full size.
                let ok = unsafe {
                    K32GetProcessMemoryInfo(
                        GetCurrentProcess(),
                        std::ptr::from_mut(&mut counters).cast(),
                        size,
                    )
                };
                ensure!(ok != 0, "Process counters unavailable");

                let memory = json!({"rss":counters.WorkingSetSize,"heapTotal":counters.PrivateUsage,"heapUsed":0,"external":0,"arrayBuffers":0});
                (
                    memory,
                    counters.PeakWorkingSetSize,
                    "Windows process counters. heapTotal is private commit.",
                )
            };
            #[cfg(target_os = "macos")]
            let (memory, peak, note) = {
                let mut info = std::mem::MaybeUninit::<libc::rusage>::zeroed();
                // SAFETY: getrusage writes the full native record on success.
                ensure!(
                    unsafe { libc::getrusage(libc::RUSAGE_SELF, info.as_mut_ptr()) } == 0,
                    "Process counters unavailable"
                );
                let peak = unsafe { info.assume_init() }.ru_maxrss;
                let ps = std::process::Command::new("/bin/ps")
                    .args(["-o", "rss=", "-p", &std::process::id().to_string()])
                    .output()?;
                ensure!(ps.status.success(), "RSS unavailable");
                let rss = std::str::from_utf8(&ps.stdout)?.trim().parse::<u64>()? * 1024;
                (json!({"rss":rss}), peak, "Darwin RSS and peak RSS in bytes")
            };
            let path = a
                .root
                .join("cache/tmp")
                .join(format!("{}.json", id("memory")));
            let report = json!({"pid":std::process::id(),"time":now(),"memory":memory,"peakWorkingSet":peak,"jobs":a.jobs.lock().unwrap().len(),"note":note});
            fs::write(&path, serde_json::to_vec_pretty(&report)?)?;
            Ok(json!({"path":path,"pid":std::process::id(),"memory":memory}))
        }
        _ => bail!("Unsupported diagnostics"),
    }
}
fn page(a: &App, sid: &str, d: &str, after: i64, watermark: i64) -> Result<Vec<(i64, String)>> {
    let db = a.db.lock().unwrap();
    let mut st=db.prepare_cached("SELECT id,seq,created,type,data FROM event WHERE aggregate_id=? AND seq>? AND seq<=? ORDER BY seq LIMIT 64")?;
    let mut result = Vec::new();
    let mut rows = st.query(params![sid, after, watermark])?;
    while let Some(r) = rows.next()? {
        let seq = r.get::<_, i64>(1)?;
        let kind = r.get::<_, String>(3)?;
        let data: V = serde_json::from_str(&r.get::<_, String>(4)?)?;
        let version = if matches!(
            kind.as_str(),
            "session.tool.success" | "session.tool.failed" | "session.deleted"
        ) {
            2
        } else {
            1
        };
        result.push((seq,json!({"id":r.get::<_,String>(0)?,"type":kind,"location":{"directory":d},"created":r.get::<_,i64>(2)?,"durable":{"aggregateID":sid,"seq":seq,"version":version},"data":data}).to_string()));
    }
    Ok(result)
}
pub fn log(a: Shared, sid: String, q: &Query) -> Result<Response> {
    let mut rx = a.events.subscribe();
    let (d, watermark) = {
        let db = a.db.lock().unwrap();
        let s = storage::session(&db, &sid)?;
        let seq = db
            .query_row(
                "SELECT seq FROM event_sequence WHERE aggregate_id=?",
                [&sid],
                |r| r.get::<_, i64>(0),
            )
            .optional()?
            .unwrap_or(-1);
        (store::key(&s["location"], "directory")?, seq)
    };
    let mut after = q
        .get("after")
        .map(|s| s.parse::<i64>())
        .transpose()?
        .unwrap_or(-1);
    let follow = q.get("follow").is_some_and(|x| x == "true");
    let stream = async_stream::stream! {
        let mut upper=watermark;let mut synced=false;
        loop{
            if after<upper{
                let (app,k,dir)=(a.clone(),sid.clone(),d.clone());
                let Ok(Ok(rows))=tokio::task::spawn_blocking(move||page(&app,&k,&dir,after,upper)).await else{break};
                if !rows.is_empty(){
                    for (seq,text) in rows{after=seq;yield Ok::<_,std::convert::Infallible>(Event::default().data(text))}
                    continue
                }
                if synced{break}
            }
            if !synced{
                let mut marker=json!({"type":"log.synced","aggregateID":sid});
                if watermark>=0{marker["seq"]=json!(watermark)}
                yield Ok(Event::default().data(marker.to_string()));
                synced=true;if !follow{break}
            }
            upper=after;
            tokio::select!{
                _=a.stop.cancelled()=>break,
                ev=rx.recv()=>match ev{
                    Ok(s)=>if s.contains(&sid)&&let Ok(v)=serde_json::from_str::<V>(&s)&&v["durable"]["aggregateID"]==sid{upper=v["durable"]["seq"].as_i64().unwrap_or(after)},
                    Err(broadcast::error::RecvError::Lagged(_))=>{upper=a.db.lock().unwrap().query_row("SELECT seq FROM event_sequence WHERE aggregate_id=?",[&sid],|r|r.get(0)).unwrap_or(after)}
                    Err(_)=>break
                }
            }
        }
    };
    Ok(Sse::new(stream)
        .keep_alive(KeepAlive::default())
        .into_response())
}
