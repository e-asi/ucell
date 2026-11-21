// Focused native Owned values, recovery and quota checks, not a benchmark.
const fs=require('fs'),path=require('path'),assert=require('assert'),{spawnSync}=require('child_process');
const root=path.resolve(__dirname,'../..'),work=path.resolve(process.argv[2]||path.join(root,'target/native-owned-check'));
fs.mkdirSync(work,{recursive:true});const binary=path.join(root,'target/debug/ucell.exe');
const cases=[
 ['owned-recovery',`fn append(items:Vec<Json>,text:String)->Vec<Json>{vec_push(items,std::json::string(text));return items;}
 actor Store{state{@id(1) items:Vec<Json>=vec_new()}
 on @id(1) Fill()->Json{state.items=append(clone(state.items),"first");std::time::sleep_ms(1);return std::json::array(clone(state.items));}
 on @id(2) Fail(index:u64)->Json{vec_push(state.items,std::json::string("scratch"));return state.items[index];}
 on @id(3) Big()->u64{items:Vec<u64>=vec_with_capacity(1000000);return len(items);}}
 fn main()->String{store=spawn(Store);filling=request(store,Store::Fill());value:Json=std::json::null();case receive(filling,Store::Fill,1000) of Ok(reply) -> begin case reply of Some(result) -> begin value=result; end; None -> begin assert(false); end end end; Err(error) -> begin assert(false); end end failed=request(store,Store::Fail(999));
 case receive(failed,Store::Fail,1000) of Ok(result) -> begin assert(false); end; Err(error) -> begin end end
 another=spawn(Store);large=request(another,Store::Big());case receive(large,Store::Big,1000) of Ok(result) -> begin assert(false); end; Err(error) -> begin end end
 stop(another,Store);return std::json::stringify(value);}`,['--memory-bytes','200000'],0,'["first"]'],
 ['fuel',`fn work(n:u64)->u64{done:u64=0;while done<n{done+=1;}return done;}fn main()->u64{std::time::sleep_ms(0);return work(10000000);}`,[],1,'E_FUEL'],
 ['depth',`fn rec(n:u64)->u64{if n==0 -> begin return 0; end end return rec(n-1);}fn main()->u64{std::time::sleep_ms(0);return rec(100);}`,['--max-depth','8'],1,'E_DEPTH'],
 ['native-check-only',`fn main(){print("captured by native profile");}`,['--check'],0,undefined],
 ['output',`fn log(){print("你好\\0");print_i64(-9223372036854775807-1);print("|");print_u64(18446744073709551615);print_bool(true);print_bool(false);}
 fn main()->u64{log();std::time::sleep_ms(0);print("done");return 1;}`,[],0,'1'],
 ['output-limit',`fn main(){print("1234");std::time::sleep_ms(0);print("56789");}`,['--output-bytes','8'],1,'E_OUTPUT'],
];
const results=[];
for(const [name,source,extra,status,expected]of cases){
 const file=path.join(work,name+'.cer'),directory=path.join(work,name);fs.writeFileSync(file,source);
 const result=spawnSync(binary,['run',file,'--native-segments',directory,'--json',...extra],{cwd:root,windowsHide:true,encoding:'utf8',timeout:60000});
 fs.writeFileSync(path.join(work,name+'.stdout.log'),result.stdout||'');fs.writeFileSync(path.join(work,name+'.stderr.log'),result.stderr||'');
 assert.ifError(result.error);assert.equal(result.status,status,result.stdout+result.stderr);
 const report=JSON.parse(result.stdout);if(status===0){assert(report.ok);if(expected!==undefined)assert.equal(report.result.value,expected);}else{assert(report.diagnostics.some(d=>d.code===expected),result.stdout);}
 if(name==='output')assert.equal(report.stdout,'你好\0-9223372036854775808|1844674407370955161510done');
 if(name==='output-limit')assert.equal(report.stdout,'1234');
 if(name==='native-check-only')assert(!fs.existsSync(directory),'check mode wrote native output');
 else{const usage=JSON.parse(fs.readFileSync(path.join(directory,'usage.json')));assert(usage.executions>0);assert.equal(usage.fallback,false);}
 results.push({name,passed:true});
}
const summary={results,fullTests:false,benchmarks:false};fs.writeFileSync(path.join(work,'summary.json'),JSON.stringify(summary,null,2)+'\n');console.log(JSON.stringify(summary));
