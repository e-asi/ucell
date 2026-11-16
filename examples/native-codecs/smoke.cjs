// Build and execute LLVM programs; this is finite functional verification.
const fs=require('fs'),path=require('path'),assert=require('assert'),{spawnSync}=require('child_process');
const root=path.resolve(__dirname,'../..'),work=path.resolve(process.argv[2]||path.join(root,'target/native-codecs-smoke'));
fs.mkdirSync(work,{recursive:true});
const compiler=path.join(root,'target/debug/ucellc'+(process.platform==='win32'?'.exe':''));
const runner=path.join(root,'target/debug/ucell'+(process.platform==='win32'?'.exe':''));
function run(name,exe,args,status=0){
 const result=spawnSync(exe,args,{cwd:root,encoding:'utf8',windowsHide:true,timeout:60000});
 fs.writeFileSync(path.join(work,name+'.stdout.log'),result.stdout||'');
 fs.writeFileSync(path.join(work,name+'.stderr.log'),result.stderr||'');
 assert.ifError(result.error);assert.strictEqual(result.status,status,result.stdout+result.stderr);return result.stdout;
}
const exe=path.join(work,'codecs'+(process.platform==='win32'?'.exe':''));
run('build',compiler,['build',path.join(__dirname,'main.cer'),exe]);
assert.strictEqual(run('native',exe,[]),'native codecs ok');
const managed=JSON.parse(run('managed',runner,['run',path.join(__dirname,'main.cer'),'--json']));
assert(managed.ok);assert.strictEqual(managed.stdout,'native codecs ok');
const project=path.join(work,'project'+(process.platform==='win32'?'.exe':''));
run('build-project',compiler,['build-project',path.join(__dirname,'project'),'app',project]);
const projectText=run('native-project',project,[]);
assert(projectText.includes('"number":18446744073709551615'));
assert.deepStrictEqual(JSON.parse(projectText),{number:18446744073709551615,text:'你好'});
const resultCase=path.join(work,'error.cer'),errorExe=path.join(work,'error'+(process.platform==='win32'?'.exe':''));
fs.writeFileSync(resultCase,'fn main()->Result<Json,String>{return std::json::parse("{");}');
run('build-error',compiler,['build',resultCase,errorExe]);run('native-error',errorExe,[],1);
const summary={all21NativeIntrinsics:true,managedParity:true,multiFileNative:true,ownedResultExitShim:true,malformedJsonExitCode:1,fullTests:false,benchmarks:false};
fs.writeFileSync(path.join(work,'summary.json'),JSON.stringify(summary,null,2)+'\n');console.log(JSON.stringify(summary));
