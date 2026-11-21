// F6 Windows service matrix. Build the chosen binaries before invoking this file.
// UCELL_TEST_BINARY / UCELL_TEST_NODED allow the identical cases on release hosts.
const fs=require('fs'),path=require('path'),assert=require('assert/strict'),{spawnSync}=require('child_process');
const root=path.resolve(__dirname,'../..'),work=path.resolve(process.argv[2]||'target/f6-service-acceptance');
fs.mkdirSync(work,{recursive:true});
const cases=[
 ['http-matrix','freeze-check.cjs',[path.join(work,'http')]],
 ['idle-lifetime','service-lifetime-check.cjs',[path.join(work,'lifetime')]],
 ...[false,true].flatMap(native=>{const label=native?'native':'managed',flag=native?['--native']:[];return [
  [`status-${label}`,'status-check.cjs',[path.join(work,'status-'+label),...flag]],
  [`events-${label}`,'events-check.cjs',[path.join(work,'events-'+label),...flag]],
  [`updates-${label}`,'online-update-check.cjs',[...flag,'--status','--events','--revisions','4']],
  [`node-${label}`,'node-check.cjs',native?[]:['--managed']],
  [`deployment-${label}`,'deployment-check.cjs',flag],
  [`resources-${label}`,'resource-check.cjs',[path.join(work,'resources-'+label),...flag]],
 ];}),
 ['updates-native-tls','online-update-check.cjs',['--native','--tls','--status','--events','--revisions','4']],
];
const summary={started:new Date().toISOString(),platform:process.platform,architecture:process.arch,binary:process.env.UCELL_TEST_BINARY||'target/debug/ucell.exe',noded:process.env.UCELL_TEST_NODED||'target/debug/ucell-noded.exe',benchmarks:false,crossMachine:false,results:[]};
const hash=file=>require('crypto').createHash('sha256').update(fs.readFileSync(file)).digest('hex');
summary.binarySha256=hash(path.resolve(root,summary.binary));summary.nodedSha256=hash(path.resolve(root,summary.noded));
summary.sourceHashes=Object.fromEntries(['main.cer',...new Set(cases.map(c=>c[1]))].map(file=>[file,hash(path.join(__dirname,file))]));
const onlyAt=process.argv.indexOf('--only'),only=onlyAt<0?null:process.argv[onlyAt+1]?.split(',');
assert(only===null||only?.length&&only.every(name=>cases.some(c=>c[0]===name)),'--only must name existing cases');
summary.selectedCases=only;
assert.equal(process.platform,'win32','This matrix currently covers Windows only');
for(const [name,script,args]of cases){
 if(only&&!only.includes(name))continue;
 console.log('START '+name);const since=Date.now();const run=spawnSync(process.execPath,[path.join(__dirname,script),...args],{cwd:root,env:{...process.env,CARGO_NET_OFFLINE:'true',CARGO_LOCKED:'true'},windowsHide:true,encoding:'utf8',timeout:900000,maxBuffer:32*1024*1024});
 fs.writeFileSync(path.join(work,name+'.stdout.log'),run.stdout||'');fs.writeFileSync(path.join(work,name+'.stderr.log'),run.stderr||'');
 const result={name,script,args,exit:run.status,signal:run.signal,error:run.error?.message,elapsedMs:Date.now()-since};summary.results.push(result);summary.finished=new Date().toISOString();summary.ok=summary.results.every(r=>r.exit===0);fs.writeFileSync(path.join(work,'summary.json'),JSON.stringify(summary,null,2)+'\n');
 console.log((run.status===0?'PASS ':'FAIL ')+name+' '+result.elapsedMs+'ms');if(run.status!==0)console.error((run.stdout||'').slice(-3000)+(run.stderr||'').slice(-6000));
}
process.exitCode=summary.ok?0:1;
