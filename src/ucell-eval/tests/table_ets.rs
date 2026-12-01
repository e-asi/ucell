use ucell_eval::{evaluate, Mode, Options};
use ucellc_mir::sum_layout::Value;

fn run(source: &str) {
    let result = evaluate(
        source,
        Mode::Program,
        Options {
            fuel: 10_000_000,
            ..Options::default()
        },
    )
    .unwrap_or_else(|e| panic!("{e:?}"));
    assert_eq!(result.outcome.error, None, "{:?}", result.outcome);
    assert_eq!(
        result.outcome.reply,
        Some(Value::Ok(Box::new(Value::Bool(true))))
    );
}

#[test]
fn set_table_scan_clear_named_and_access_control() {
    run(r#"
    actor Owner {
        on CreateProtected()->Result<u64,String>{
            t=std_table:new(16,4096)?;
            assert(std_table:put(t,<<"a">>,<<"1">>)?) ;
            assert(std_table:put(t,<<"b">>,<<"2">>)?) ;
            assert(std_table:put(t,<<"c">>,<<"3">>)?) ;
            assert(std_table:set_access(t,"protected")?) ;
            assert(std_table:register_name(t,"cfg")?) ;
            assert(not std_table:register_name(t,"cfg")?) ;
            return Ok(t);
        }
        on MakePrivate(t:u64)->Result<bool,String>{
            return std_table:set_access(t,"private");
        }
    }
    fn main()->Result<bool,String>{
        a=spawn(Owner);
        t=call(a,Owner::CreateProtected())?;
        // Named lookup from another actor works.
        assert(case std_table:lookup_name("cfg")? of Some(h) -> h==t; None -> false end);
        assert(std_table:size(t)?==3);
        assert(std_table:used_bytes(t)?==6);
        // Protected allows reads and scan from non-owner, rejects writes.
        assert(case std_table:get(t,<<"a">>) ? of Some(v) -> len(v)==1 andalso v[0]==49; None -> false end);
        assert(case std_table:put(t,<<"d">>,<<"4">>) of Err(_) -> true; _ -> false end);
        // Paginated scan across all entries.
        cursor:u64=0;
        total:u64=0;
        done:bool=false;
        while not done {
            page=std_table:scan(t,cursor,2)?;
            {next_cursor,items}=page;
            total+=len(items);
            cursor=next_cursor;
            if cursor==0 -> begin done=true; end end
        }
        assert(total==3);
        // Switch to private: non-owner reads are also rejected.
        assert(call(a,Owner::MakePrivate(t))?);
        assert(case std_table:get(t,<<"a">>) of Err(_) -> true; _ -> false end);
        stop(a,Owner);
        // Owner exit unregisters the table name automatically.
        assert(case std_table:lookup_name("cfg")? of None -> true; _ -> false end);
        return Ok(true);
    }"#);
}

#[test]
fn ordered_set_table_navigation_range_prefix_and_clear() {
    run(r#"
    fn main()->Result<bool,String>{
        t=std_ordered_set_table:new(32,4096)?;
        assert(std_ordered_set_table:register_name(t,"idx")?) ;
        assert(case std_ordered_set_table:lookup_name("idx")? of Some(h) -> h==t; None -> false end);
        assert(std_ordered_set_table:put(t,<<"user:02">>,<<"bob">>)?) ;
        assert(std_ordered_set_table:put(t,<<"user:01">>,<<"alice">>)?) ;
        assert(std_ordered_set_table:put(t,<<"user:03">>,<<"carol">>)?) ;
        assert(std_ordered_set_table:put(t,<<"item:01">>,<<"sword">>)?) ;
        assert(std_ordered_set_table:size(t)?==4);
        assert(case std_ordered_set_table:first(t)? of Some(p) -> begin {k,_}=p; len(k)==7 andalso k[0]==105 andalso k[6]==49 end; None -> false end);
        assert(case std_ordered_set_table:last(t)? of Some(p) -> begin {k,_}=p; len(k)==7 andalso k[0]==117 andalso k[6]==51 end; None -> false end);
        assert(case std_ordered_set_table:next(t,<<"item:01">>) ? of Some(p) -> begin {k,_}=p; len(k)==7 andalso k[0]==117 andalso k[6]==49 end; None -> false end);
        assert(case std_ordered_set_table:prev(t,<<"user:02">>) ? of Some(p) -> begin {k,_}=p; len(k)==7 andalso k[0]==117 andalso k[6]==49 end; None -> false end);
        users=std_ordered_set_table:prefix(t,<<"user:">>,10)?;
        assert(len(users)==3);
        sub=std_ordered_set_table:range(t,<<"user:01">>,<<"user:02">>,10)?;
        assert(len(sub)==2);
        assert(std_ordered_set_table:remove_range(t,<<"user:01">>,<<"user:02">>) ? == 2);
        assert(std_ordered_set_table:size(t)?==2);
        assert(std_ordered_set_table:clear(t)?==2);
        assert(std_ordered_set_table:size(t)?==0);
        assert(std_ordered_set_table:used_bytes(t)?==0);
        assert(std_ordered_set_table:close(t)?);
        return Ok(true);
    }"#);
}

#[test]
fn bag_and_duplicate_bag_tables_semantics() {
    run(r#"
    fn main()->Result<bool,String>{
        // ETS bag: deduplicates identical (key, value) pairs.
        b=std_bag_table:new(16,2048)?;
        assert(std_bag_table:insert(b,<<"tag">>,<<"rust">>)?) ;
        assert(not std_bag_table:insert(b,<<"tag">>,<<"rust">>)?) ;
        assert(std_bag_table:insert(b,<<"tag">>,<<"ucell">>)?) ;
        assert(std_bag_table:size(b)?==2);
        assert(std_bag_table:count(b,<<"tag">>) ? == 2);
        assert(std_bag_table:contains(b,<<"tag">>,<<"rust">>)?) ;
        vals=std_bag_table:lookup(b,<<"tag">>) ?;
        assert(len(vals)==2);
        assert(std_bag_table:delete_object(b,<<"tag">>,<<"rust">>) ? == 1);
        assert(not std_bag_table:contains(b,<<"tag">>,<<"rust">>)?) ;
        assert(std_bag_table:delete_key(b,<<"tag">>) ? == 1);
        assert(std_bag_table:size(b)?==0);
        assert(std_bag_table:used_bytes(b)?==0);
        assert(std_bag_table:close(b)?);

        // ETS duplicate_bag: preserves identical (key, value) pairs.
        d=std_duplicate_bag_table:new(16,2048)?;
        assert(std_duplicate_bag_table:insert(d,<<"ev">>,<<"click">>)?) ;
        assert(std_duplicate_bag_table:insert(d,<<"ev">>,<<"click">>)?) ;
        assert(std_duplicate_bag_table:insert(d,<<"ev">>,<<"view">>)?) ;
        assert(std_duplicate_bag_table:size(d)?==3);
        assert(std_duplicate_bag_table:count(d,<<"ev">>) ? == 3);
        assert(std_duplicate_bag_table:delete_object(d,<<"ev">>,<<"click">>) ? == 2);
        assert(std_duplicate_bag_table:size(d)?==1);
        assert(std_duplicate_bag_table:clear(d)?==1);
        assert(std_duplicate_bag_table:used_bytes(d)?==0);
        assert(std_duplicate_bag_table:close(d)?);
        return Ok(true);
    }"#);
}
