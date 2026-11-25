//! Exercise the real resident Actor group, including catalog-driven Shared GC.
use std::time::{Duration, Instant};
use ucell_eval::resident::{Plan, Session};
use ucellc_mir::sum_layout::Value;

const ROWS: u64 = 2048;
const ACTORS: &str = r#"
actor Owner {
    on Reserve()->Result<u64,String>{
        table=std::table::new(262144,67108864)?;
        std::table::new(262144,67108864)?;
        std::table::new(262144,67108864)?;
        std::table::new(262144,67108864)?;
        return Ok(table);
    }
}
actor Root {
    state { owner:Option<ActorRef<Owner>>=None; table:u64=0; }
    on Start()->Result<u64,String>{
        owner=spawn(Owner);
        case call(owner,Owner::Reserve()) of
            Ok(table) -> begin state.owner=Some(owner);state.table=table;return Ok(table); end;
            Err(reason) -> begin stop(owner,Owner);return Err(reason); end
        end
    }
    on Full()->Result<u64,String>{return std::table::new(1,1);}
    on Fill(count:u64)->Result<u64,String>{
        i:u64=0;
        while i<count {
            key=<<i/256,i%256>>;
            assert(std::table::put_if_absent(state.table,key,<<i%256,i/256>>)?);
            i+=1;
        }
        return Ok(i);
    }
    on Verify(count:u64)->Result<u64,String>{
        i:u64=0;
        while i<count {
            case std::table::get(state.table,<<i/256,i%256>>)? of
                Some(value) -> begin assert(len(value)==2);assert(value[0]==i%256);assert(value[1]==i/256); end;
                None -> begin return Err("missing row"); end
            end
            i+=1;
        }
        return Ok(i);
    }
    on StopOwner()->bool{
        case state.owner of Some(owner) -> begin stop(owner,Owner); end; None -> begin return false; end end
        state.owner=None;
        return true;
    }
    on Stale()->Result<Option<Binary>,String>{return std::table::get(state.table,<<0,0>>);}
    SHARED_HANDLER
}
"#;

fn request(session: &mut Session, input: &str) -> Value {
    let outcome = session
        .request(input)
        .unwrap_or_else(|e| panic!("{input}: {e:?}"))
        .outcome;
    assert_eq!(outcome.error, None, "{input}");
    outcome.reply.expect("expected a business reply")
}

#[test]
fn table_rows_survive_shared_collection_and_owner_exit_releases_domain_quotas() {
    for with_gc in [false, true] {
        let shared = if with_gc {
            "on Orphan()->Result<bool,String>{cell:Shared<u64>=shared_new(7)?;return Ok(true);}"
        } else {
            ""
        };
        let source = ACTORS.replace("SHARED_HANDLER", shared);
        let mut session = Plan::compile(&source, "Root", Default::default())
            .unwrap()
            .start()
            .unwrap();
        let ok_rows = Value::Ok(Box::new(Value::U64(ROWS)));
        let first = request(&mut session, "Start()");
        assert!(matches!(first, Value::Ok(_)));
        assert!(matches!(request(&mut session, "Full()"), Value::Err(_)));
        assert_eq!(request(&mut session, &format!("Fill({ROWS})")), ok_rows);
        if with_gc {
            let before = session.shared_stats().passes;
            assert_eq!(
                request(&mut session, "Orphan()"),
                Value::Ok(Box::new(Value::Bool(true)))
            );
            let deadline = Instant::now() + Duration::from_secs(5);
            loop {
                let stats = session.shared_stats();
                if stats.passes >= before + 3
                    && stats.created == 1
                    && stats.collected == 1
                    && stats.live == 0
                {
                    break;
                }
                assert!(
                    Instant::now() < deadline,
                    "no Shared collection progress: {stats:?}"
                );
                std::thread::sleep(Duration::from_millis(5));
            }
        }
        assert_eq!(request(&mut session, &format!("Verify({ROWS})")), ok_rows);
        if !with_gc {
            let stats = session.shared_stats();
            assert_eq!(
                (stats.passes, stats.created, stats.live, stats.root_leases),
                (0, 0, 0, 0)
            );
        }
        assert_eq!(request(&mut session, "StopOwner()"), Value::Bool(true));
        assert!(matches!(request(&mut session, "Stale()"), Value::Err(_)));
        // An invalidated handle can precede the return of its capacity. Each
        // failed attempt also retires any partial reservations from that turn.
        let deadline = Instant::now() + Duration::from_secs(5);
        let second = loop {
            let value = request(&mut session, "Start()");
            if matches!(value, Value::Ok(_)) {
                break value;
            }
            assert!(matches!(&value, Value::Err(reason) if matches!(reason.as_ref(),Value::Text(message) if message.contains("resource limit"))), "{value:?}");
            assert!(
                Instant::now() < deadline,
                "capacity was not returned: {value:?}"
            );
            std::thread::sleep(Duration::from_millis(5));
        };
        assert!(matches!(second, Value::Ok(_)));
        assert_ne!(first, second);
        assert!(matches!(request(&mut session, "Full()"), Value::Err(_)));
    }
}
