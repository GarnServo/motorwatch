# Run with PowerShell 7 from the Motorwatch repository root.
# Requires Docker Desktop with Linux containers. No host data or keys mounted.
# Default mode reports observations. -Strict fails on premature expiry or missing fields.
param([switch]$Markets,[switch]$Projection,[switch]$Strict,[switch]$Writes,[switch]$Profile,[switch]$Quick)
$ErrorActionPreference='Stop'
$tag="mw-fixtures-"+[guid]::NewGuid().ToString("N")
$df=Get-Content Dockerfile -Raw
$tests=@'
COPY <<'END_SCRAPE' /tmp/scrape_tests

#[test]
fn audit_listing_writes()->Result<()>{
    let file=std::env::temp_dir().join("writes.db");
    let mut c=Connection::open(&file)?;
    init(&c)?;
    c.execute_batch("PRAGMA wal_autocheckpoint=0;")?;
    for pass in 0..9 {
        if pass==7 {
            assert!(!deals::write_probe_matches(&c)?.is_empty());
            assert_eq!(c.query_row("SELECT count(*) FROM alert_results",[],|r|r.get::<_,i64>(0))?,1);
        }
        if pass>0 {c.execute_batch("UPDATE listings SET last_seen='yesterday',is_new=0")?;}
        c.execute_batch("PRAGMA wal_checkpoint(TRUNCATE)")?;
        let changed=[5000,0,1,50,500,1250,5000,0,5000][pass];
        let cars=(1..=5000).map(|i|(i.to_string(),json!({"title":"Example","make":"bmw","model":format!("model{}",i%20),"year":2020,"price":10000+i+if pass==7 { 6 } else if pass>1 && i<=changed { pass as i32 } else { 0 },"km":1000,"kind":"classifieds","url":"link"}))).collect();
        let before=c.total_changes();
        let start=std::time::Instant::now();
        save(&mut c,cars,&[])?;
        let elapsed=start.elapsed();
        let bytes=std::fs::metadata(file.with_extension("db-wal"))?.len();
        eprintln!("WRITES pass={pass} changed={changed}/5000 ({:.2}%) elapsed={elapsed:?} changes={} wal={bytes}",changed as f64/50.,c.total_changes()-before);
        let (n,price):(i64,i64)=c.query_row("SELECT count(*),min(price) FROM listings WHERE last_seen<>'yesterday'",[],|r|Ok((r.get(0)?,r.get(1)?)))?;
        assert_eq!((n,price),(5000,10001+[0,0,1,3,4,5,6,6,8][pass]));
        if pass==8 {
            let patched=deals::write_probe_matches(&c)?;
            c.execute("DELETE FROM alert_results",[])?;
            assert_eq!(patched,deals::write_probe_matches(&c)?);
        }
    }
    Ok(())
}
#[test]
fn audit_local_navigation() -> Result<()> {
    use std::time::Instant;
    let server=tiny_http::Server::http("127.0.0.1:18963").unwrap();
    let counter=std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let count=counter.clone();
    thread::spawn(move || {
        for req in server.incoming_requests(){
            let body = if req.url().contains("/listing/"){
                count.fetch_add(1,Ordering::Relaxed);
                let tag="<tm-vehicle-basic-detail><svg aria-label='Transmission'></svg>Manual</tm-vehicle-basic-detail>";
                if req.url().ends_with("/8"){
                    format!("{tag}<script>setTimeout(()=>document.body.insertAdjacentHTML('beforeend',\"<tm-vehicle-basic-detail><svg aria-label='Seats'></svg>5</tm-vehicle-basic-detail>\"),650)</script>")
                }else{tag.to_string()}
            }else{
                let mut cards=String::from("<tm-search-header-result-count>8 results</tm-search-header-result-count>");
                for i in 1..=8{
                    cards+=&format!("<div><a href='https://www.trademe.co.nz/a/motors/cars/bmw/i8/listing/{i}'>2017 BMW i8<br>41,000 km<br>Asking price ${}</a></div>",40000+i*5000);
                }
                cards
            };
            let _=req.respond(tiny_http::Response::from_string(body).with_header("Content-Type: text/html".parse::<tiny_http::Header>().unwrap()));
        }
    });
    let mut c=Connection::open_in_memory()?;
    init(&c)?;
    for pass in 0..3 {
        if pass==2{c.execute("UPDATE listings SET price=1 WHERE listing_id='1'",[])?;}
        let t=Instant::now();
        let filter=Filter{make:Some("BMW".into()),model:json!("i8"),..Default::default()};
        let result=collect(&mut c,vec![filter],1)?;
        let n:i64=c.query_row("SELECT count(*) FROM listings WHERE expired_at IS NULL AND json_extract(specs,'$.Transmission')='Manual'",[],|r|r.get(0))?;
        let seats:Option<String>=c.query_row("SELECT json_extract(specs,'$.Seats') FROM listings WHERE listing_id='8'",[],|r|r.get(0))?;
        eprintln!("AUDIT pass={pass} elapsed={:?} requests={} manual={n} delayed_seats={seats:?} {result}",t.elapsed(),counter.load(Ordering::Relaxed));
        assert_eq!(n,8);
        assert_eq!(seats.as_deref(),Some("5"));
        assert_eq!(counter.load(Ordering::Relaxed),[8,8,9][pass]);
    }
    Ok(())
}

#[test]
fn audit_delayed_fields_and_empty_state()->Result<()> {
    let server=tiny_http::Server::http("127.0.0.1:18963").unwrap();
    let mode=std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let state=mode.clone();
    thread::spawn(move || {
        for req in server.incoming_requests(){
            let url=req.url();
            let body=if let Some((_,id))=url.split_once("/listing/"){
                let delay=id.parse::<u32>().unwrap();
                format!(r#"<tm-vehicle-basic-detail><svg aria-label="Transmission"></svg>Manual</tm-vehicle-basic-detail><script>setTimeout(()=>document.body.insertAdjacentHTML('beforeend','<tm-vehicle-basic-detail><svg aria-label="Seats"></svg>5</tm-vehicle-basic-detail>'),{delay})</script>"#)
            }else if state.load(Ordering::Relaxed)==1{
                "<tm-search-header-result-count>2 results</tm-search-header-result-count><a href='https://www.trademe.co.nz/a/motors/cars/bmw/i8/listing/123'>2017 BMW i8<br>41,000 km<br>Asking price $62,000</a>".to_owned()
            }else if state.load(Ordering::Relaxed)==3{
                "<tm-search-header-result-count>0 results</tm-search-header-result-count><a href='https://www.trademe.co.nz/a/motors/cars/bmw/i8/listing/123'>2017 BMW i8<br>41,000 km<br>Asking price $62,000</a>".to_owned()
            }else if state.load(Ordering::Relaxed)>=2{
                if state.load(Ordering::Relaxed)==2{state.store(3,Ordering::Relaxed);}
                "<tm-search-header-result-count>0 results</tm-search-header-result-count>".to_owned()
            }else{
                r#"<tm-search-header-result-count>0 results</tm-search-header-result-count><script>setTimeout(()=>{document.querySelector('tm-search-header-result-count').innerText='1 result';document.body.insertAdjacentHTML('beforeend',"<a href='https://www.trademe.co.nz/a/motors/cars/bmw/i8/listing/123'>2017 BMW i8<br>41,000 km<br>Asking price $62,000</a>")},3000)</script>"#.to_string()
            };
            let _=req.respond(tiny_http::Response::from_string(body).with_header("Content-Type: text/html".parse::<tiny_http::Header>().unwrap()));
        }
    });
    let b=Browser::open()?;
    let mut missed=0;
    for id in ["1","300","650","1000"]{
        let t=std::time::Instant::now();
        let got=b.details(id,&format!("https://www.trademe.co.nz/a/motors/cars/bmw/i8/listing/{id}"))?;
        let elapsed=t.elapsed();
        thread::sleep(Duration::from_millis(1100));
        let later=b.post(&format!("{}/execute/sync",b.session),json!({"script":include_str!("details.js"),"args":[id]}))?;
        assert_eq!(later["Seats"],"5");
        if later != got {missed+=1;}
        eprintln!("AUDIT delay={id} returned={got} later={later} elapsed={elapsed:?}");
    }
    drop(b);
    let mut c=Connection::open_in_memory()?;
    init(&c)?;
    c.execute("INSERT INTO listings(listing_id,make,model,year,price) VALUES('123','bmw','i8',2017,62000)",[])?;
    let filter=Filter{make:Some("BMW".into()),model:json!("i8"),..Default::default()};
    let msg=collect(&mut c,vec![filter.clone()],1)?;
    let active:i64=c.query_row("SELECT count(*) FROM listings WHERE expired_at IS NULL",[],|r|r.get(0))?;
    eprintln!("AUDIT temporary_zero active={active} result={msg} missed={missed}");
    if std::env::var("AUDIT_STRICT").as_deref()==Ok("1"){
        assert_eq!((missed,active),(0,1),"delayed fields missed or active listing closed");
    }
    c.execute("INSERT INTO listings(listing_id,make,model,year,price) VALUES('456','bmw','i8',2017,70000)",[])?;
    for (step,expected) in [(1,2),(2,2),(4,0)]{
        mode.store(step,Ordering::Relaxed);
        let result=collect(&mut c,vec![filter.clone()],1)?;
        let active:i64=c.query_row("SELECT count(*) FROM listings WHERE expired_at IS NULL",[],|r|r.get(0))?;
        eprintln!("AUDIT coverage step={step} active={active} {result}");
        assert_eq!(active,expected);
    }
    Ok(())
}

#[test]
fn audit_relisting()->Result<()> {
    let mut c=Connection::open_in_memory()?;
    init(&c)?;
    for (n,models) in [(1000,1),(2000,1),(4000,1),(4000,100)]{
        c.execute("DELETE FROM listings",[])?;
        let make=|base:i64| (0..n).map(|i|((i+base).to_string(),json!({"title":"BMW","make":"BMW","model":format!("M{}",i%models),"price":10000+i,"km":10000+i+base,"year":2019,"url":"url"}))).collect();
        let t=std::time::Instant::now();
        save(&mut c,make(0),&[])?;
        let seed=t.elapsed();
        let cars=make(100000);
        let start=std::time::Instant::now();
        let closed=reconcile(&c,&cars,&[(Filter::default(),String::new())],"now",&Default::default())?;
        assert_eq!(closed,n as usize);
        eprintln!("AUDIT reconcile n={n} models={models} seed={seed:?} elapsed={:?}",start.elapsed());
    }
    Ok(())
}

END_SCRAPE
COPY <<'END_DEALS' /tmp/deal_tests

pub(super) fn write_probe_matches(c:&Connection)->Result<Vec<V>> {
    let cfg=json!({"generic":{"enabled":true}});
    queue(c,vec![Filter{min_discount:Some(10.),..Default::default()}],&[],&Default::default(),&cfg)?
        .iter().map(|item| Ok(serde_json::to_value(item.review())?)).collect()
}

#[test]
fn audit_markets() -> Result<()> {
    use std::time::Instant;
    let c=Connection::open_in_memory()?;
    init(&c)?;
    for (n,models) in [(10000,1),(20000,1),(50000,100),(100000,100)]{
        let start=Instant::now();
        c.execute_batch(&format!("DELETE FROM listings; WITH RECURSIVE ids(i) AS (SELECT 1 UNION ALL SELECT i+1 FROM ids WHERE i<{n}) INSERT INTO listings(listing_id,title,price,kilometres,year,make,model,url,date_scraped,specs,listed_as) SELECT i,'BMW '||i,10000+((i*7919)%10001),10000+i,2019,'BMW','Model'||(i%{models}),'link',datetime('now'),json_object('Transmission','Manual','Body style','Sedan','Fuel type','Petrol'),'classifieds' FROM ids;"))?;
        eprintln!("AUDIT seed n={n} models={models} elapsed={:?}",start.elapsed());
        for mode in ["default","attributes","km","km-all"]{
            let mut f=Filter{min_discount:Some(10.),..Default::default()};
            if mode=="attributes"{f.attributes.insert("Transmission".into(),"manual".into());}
            if mode=="km"{f.km_window=Some(5000);}
            if mode=="km-all"{f.km_window=Some(500000);}
            let start=Instant::now();
            let rows=matches(&c,&f,&[])?;
            let sum:i64=rows.iter().map(|d|d.alert.price).sum();
            eprintln!("AUDIT match n={n} models={models} mode={mode} deals={} checksum={sum} elapsed={:?}",rows.len(),start.elapsed());
        }
    }
    let cfg=json!({"generic":{"enabled":true}});
    for age in [0,1]{
        if age==1 { c.execute("UPDATE listings SET date_scraped='2020-01-01' WHERE listing_id%10!=0",[])?; }
        let t=Instant::now();
        let items=queue(&c,vec![Filter{min_discount:Some(10.),..Default::default()}],&[],&Default::default(),&cfg)?;
        eprintln!("AUDIT queue n=100000 older90pct={age} items={} elapsed={:?}",items.len(),t.elapsed());
        let repeat=Instant::now();
        let cached=queue(&c,vec![Filter{min_discount:Some(10.),..Default::default()}],&[],&Default::default(),&cfg)?;
        eprintln!("AUDIT persisted n=100000 older90pct={age} elapsed={:?}",repeat.elapsed());
        assert!(items.iter().map(Item::id).eq(cached.iter().map(Item::id)));
    }
    Ok(())
}

#[test]
fn audit_delivery() -> Result<()> {
    use std::time::Instant;
    let receiver=tiny_http::Server::http("127.0.0.1:0").unwrap();
    let url=format!("http://{}/",receiver.server_addr());
    let server=thread::spawn(move||{
        for _ in 0..48{
            let mut req=receiver.recv_timeout(Duration::from_secs(40)).unwrap().unwrap();
            let mut body=Vec::new();
            req.as_reader().read_to_end(&mut body).unwrap();
            eprintln!("AUDIT webhook bytes={}",body.len());
            if let Ok(delay)=std::env::var("AUDIT_RESPONSE_MS"){
                thread::sleep(Duration::from_millis(delay.parse().unwrap()));
            }
            req.respond(tiny_http::Response::empty(204)).unwrap();
        }
    });
    for n in [1,100,1000,10000] {
        let c=Connection::open_in_memory()?;
        init(&c)?;
        let items:Vec<_>=(1..=n).map(|i|Item{
            expires:i64::MAX,deal:Deal{market:Default::default(),scraped:0,id:i.to_string(),alert:alert::Alert::sample()},rules:vec!["cars".into()],
            channels:vec!["email","discord","generic"],overrides:vec![]
        }).collect();
        let all=Instant::now();
        let mut sent=Duration::ZERO;
        let cfg=json!({"discord":{"secret":url},"generic":{"secret":url}});
        let mut delivery=notify::Delivery::new(&cfg);
        let result=deliver(&c,&items,|k,alerts|{
            let t=Instant::now();
            if k=="email" {
                let bytes=email::parts("Test",alerts).formatted();
                eprintln!("AUDIT MIME bytes={}",bytes.len());
            }else{
                delivery.send(k,"Test",alerts)?;
            }
            let elapsed=t.elapsed();
            sent+=elapsed;
            eprintln!("AUDIT send n={n} via={k} elapsed={elapsed:?}");
            Ok(())
        })?;
        let total=all.elapsed();
        eprintln!("AUDIT deliver n={n} total={total:?} other={:?} result={result}",total-sent);
        assert_eq!(c.query_row("SELECT COUNT(*) FROM sent",[],|r|r.get::<_,i32>(0))?,n*3);
    }
    server.join().unwrap();
    Ok(())
}

#[test]
fn audit_cohort_boundary()->Result<()> {
    let c=Connection::open_in_memory()?;
    init(&c)?;
    c.execute_batch("WITH RECURSIVE ids(i) AS (SELECT 1 UNION ALL SELECT i+1 FROM ids WHERE i<131072) INSERT INTO listings(listing_id,title,price,kilometres,year,make,model,url,date_scraped,listed_as) SELECT i,'Car',CASE WHEN i<=1000 THEN 100 ELSE 200 END,10000+i,2019,'BMW','M','link',datetime('now'),'classifieds' FROM ids;")?;
    let f=Filter{max_price:Some(100),..Default::default()};
    for n in [131072,131073]{
        if n==131073{c.execute("INSERT INTO listings(listing_id,title,price,kilometres,year,make,model,url,date_scraped,listed_as) VALUES('last','Car',200,10000,2019,'BMW','M','link',datetime('now'),'classifieds')",[])?;}
        for _ in 0..3 {
            let t=std::time::Instant::now();
            let deals=matches(&c,&f,&[])?;
            assert_eq!(deals.len(),1000);
            assert_eq!(deals[0].alert.comparisons,n-1);
            eprintln!("AUDIT boundary n={n} eligible=1000 elapsed={:?}",t.elapsed());
        }
    }
    Ok(())
}

END_DEALS
RUN --mount=type=cache,id=motorwatch-fixture-tests,target=/work/target --mount=type=cache,target=/usr/local/cargo/registry <<'END_BUILD'
set -eu
cat /tmp/scrape_tests >> src/scrape.rs
cat /tmp/deal_tests >> src/deals.rs
cat /tmp/projection_tests >> src/browse.rs
sed -i '/fn post(\&self, url: \&str, data: V) -> Result<V> {/a\        let mut data=data; if url.ends_with("/url") {let dest=data["url"].as_str().unwrap().replace("https://www.trademe.co.nz","http://127.0.0.1:18963");data["url"]=json!(dest);}' src/scrape.rs
touch src/main.rs && cargo test --release --locked --no-run 2>/tmp/log || { cat /tmp/log; exit 1; }
cat /tmp/log
cp "$(sed -n 's/^.*(\(target\/release\/.*\/motors-[a-f0-9]*\))$/\1/p' /tmp/log)" /audit
END_BUILD
'@
$tests="COPY <<'END_PROJECTION' /tmp/projection_tests`n"+(Get-Content "$PSScriptRoot/profiling/ProjectionProfile.rs" -Raw)+"`nEND_PROJECTION`n"+$tests
if($Quick){
    $tests=$tests.Replace('(50000,100),(100000,100)','(25000,100)').Replace('queue n=100000','queue n=25000').Replace('131072','8192').Replace('131073','8193')
}
$df=$df.Substring(0,$df.IndexOf('RUN --mount'))+$tests+[char]10+$df.Substring($df.IndexOf('FROM debian:')).Replace('/motors','/audit').Replace('["motors"]','["audit"]')

$df | docker build --progress plain -t $tag -f - .
if($LASTEXITCODE){throw 'Fixture build failed'}
try {
    if ($Projection){
        docker run --rm --init --network none $tag --test-threads=1 --nocapture audit_projection
        if($LASTEXITCODE){throw 'Projection probe failed'}
        return
    }
    if ($Markets){
        docker run --rm --init --network none $tag --test-threads=1 --nocapture audit_markets
        if($LASTEXITCODE){throw 'Market probe failed'}
        return
    }
    if ($Writes){
        # Fresh containers keep WAL history and insertion order independent.
        foreach ($sample in 1..5) {
            Write-Output "WRITE SAMPLE $sample"
            docker run --rm --init --network none $tag --test-threads=1 --nocapture audit_listing_writes
            if($LASTEXITCODE){throw 'Write probe failed'}
        }
        return
    }
    if ($Profile){
        $runner=@'
set -eu
snapshot(){
 echo "RESOURCE $1 bytes=$(cat /sys/fs/cgroup/memory.current) peak=$(cat /sys/fs/cgroup/memory.peak) $(head -1 /sys/fs/cgroup/cpu.stat) $(grep -E '^(anon|file|kernel) ' /sys/fs/cgroup/memory.stat | xargs)"
}
snapshot start
audit --test-threads=1 --nocapture "$1"
snapshot finish
'@
        foreach($case in 'audit_local_navigation','audit_delivery','audit_markets'){
            Write-Output "RESOURCE $case"
            docker run --rm --init --network none -e MOTORWATCH_TIMINGS=1 --entrypoint bash $tag -c $runner bash $case
            if($LASTEXITCODE){throw "Profile failed for $case"}
        }
        Write-Output "RESOURCE audit_delivery with 50 ms imposed per webhook"
        docker run --rm --init --network none -e AUDIT_RESPONSE_MS=50 --entrypoint bash $tag -c $runner bash audit_delivery
        if($LASTEXITCODE){throw 'Delayed delivery profile failed'}
        return
    }
    $flag = [int]$Strict.IsPresent
    # Each browser fixture owns its loopback listener until the process exits.
    docker run --rm --init --network none -e MOTORWATCH_TIMINGS=1 $tag --test-threads=1 --nocapture audit_ --skip audit_delayed
    if($LASTEXITCODE){throw 'Load or navigation test failed'}
    docker run --rm --init --network none -e MOTORWATCH_TIMINGS=1 -e "AUDIT_STRICT=$flag" $tag --test-threads=1 --nocapture audit_delayed
    if($LASTEXITCODE){throw 'Fixture assertions failed. Review the AUDIT lines above.'}
} finally {
    docker image rm $tag
}
