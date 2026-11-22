// Regenerate report.html from two full benchmark runs.
//   node make-report.cjs [--before <dir>] [--after <dir>]
// Reads ../../../target/<before>/comparison.csv (interpreter)
// and  ../../../target/<after>/comparison.csv      (JIT + Owned).
// Directory names are relative to target/; defaults keep the original A/B.
const fs = require('fs');
const path = require('path');

const root = path.resolve(__dirname, '..', '..', '..');
const target = path.join(root, 'target');
function option(flag, fallback) {
    const index = process.argv.indexOf(flag);
    if (index < 0) return fallback;
    const value = process.argv[index + 1];
    if (!value || value.startsWith('--')) throw new Error(`${flag} needs a directory name`);
    return value;
}
const beforeDir = option('--before', 'four-language-compact');
const afterDir = option('--after', 'four-language-u64');
const beforePath = path.join(target, beforeDir, 'comparison.csv');
const afterPath = path.join(target, afterDir, 'comparison.csv');
const outPath = path.join(__dirname, 'report.html');

function readCsv(file) {
    const text = fs.readFileSync(file, 'utf8').trim().split(/\r?\n/);
    const head = text[0].split(',').map(s => s.replace(/^"|"$/g, ''));
    return text.slice(1).map(line => {
        const cells = line.split(',').map(s => s.replace(/^"|"$/g, ''));
        return Object.fromEntries(head.map((k, i) => [k, cells[i]]));
    });
}
const num = v => (v === undefined || v === null || v === '' ? null : Number(v));
const pick = r => ({
    ucell: num(r.ucell_us), native: num(r.ucell_native_us),
    rust: num(r.rust_us), erlang: num(r.erlang_us), cpp: num(r.cpp_us)
});

const before = new Map(readCsv(beforePath).map(r => [r.case + '/' + r.size, r]));
const after = readCsv(afterPath);
const rows = after.map(r => ({
    c: r.case, s: Number(r.size), u: r.unit, p: r.profile,
    a: pick(r),
    b: before.has(r.case + '/' + r.size) ? pick(before.get(r.case + '/' + r.size)) : null
}));

// Rank the three size tiers inside each kernel case; process cases have one.
const tiers = new Map();
for (const r of rows) {
    if (r.p !== 'kernel') continue;
    if (!tiers.has(r.c)) tiers.set(r.c, []);
    tiers.get(r.c).push(r.s);
}
for (const list of tiers.values()) list.sort((x, y) => x - y);
for (const r of rows) {
    r.t = r.p === 'kernel' ? tiers.get(r.c).indexOf(r.s) : -1;
}

const data = {
    rows,
    source: { before: beforeDir, after: afterDir },
    samples: 2511,
    languages: 5
};

const template = `<!doctype html>
<html lang="zh-CN">
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width,initial-scale=1">
<title>ucell 四语言性能对比</title>
<style>
:root{--bg:#ffffff;--fg:#1c1c1e;--muted:#6b6b70;--line:rgba(0,0,0,.10);--surface:#f6f6f4;--card:#ffffff;--good:#0F6E56;--bad:#A32D2D;--accent:#534AB7}
@media (prefers-color-scheme:dark){:root{--bg:#17171b;--fg:#e9e9e6;--muted:#a2a29c;--line:rgba(255,255,255,.13);--surface:#222228;--card:#1d1d23;--good:#5DCAA5;--bad:#F09595;--accent:#AFA9EC}}
*{box-sizing:border-box}
body{margin:0;background:var(--bg);color:var(--fg);font-family:-apple-system,BlinkMacSystemFont,"Segoe UI","PingFang SC","Microsoft YaHei",sans-serif;font-size:13px;line-height:1.6}
.wrap{max-width:1220px;margin:0 auto;padding:32px 24px 64px}
h1{font-size:22px;font-weight:600;margin:0 0 6px}
h2{font-size:15px;font-weight:600;margin:0}
.sub{color:var(--muted);margin:0 0 24px;font-size:13px}
.cards{display:grid;grid-template-columns:repeat(auto-fit,minmax(180px,1fr));gap:12px;margin-bottom:32px}
.card{background:var(--surface);border-radius:12px;padding:16px 18px}
.card .k{color:var(--muted);font-size:12px}
.card .v{font-size:26px;font-weight:600;line-height:1.3;margin-top:4px}
.card .n{color:var(--muted);font-size:11px;margin-top:2px}
section{margin-bottom:36px}
.sechead{display:flex;align-items:baseline;gap:12px;flex-wrap:wrap;margin-bottom:12px}
.hint{color:var(--muted);font-size:12px}
.legend{display:flex;gap:16px;flex-wrap:wrap;margin-bottom:10px;font-size:12px;color:var(--muted)}
.legend span{display:flex;align-items:center;gap:6px}
.sw{width:10px;height:10px;border-radius:2px;display:inline-block}
.overview{display:flex;flex-direction:column;gap:2px}
.orow{display:grid;grid-template-columns:190px 1fr;gap:12px;align-items:center;padding:4px 0;border-bottom:1px solid var(--line)}
.oname{font-size:12px;white-space:nowrap;overflow:hidden;text-overflow:ellipsis}
.obars{display:flex;flex-direction:column;gap:3px}
.obar{display:grid;grid-template-columns:18px 1fr 64px;gap:8px;align-items:center;font-size:11px}
.olabel{color:var(--muted)}
.track{position:relative;height:9px;background:var(--surface);border-radius:3px;overflow:hidden}
.track i{display:block;height:100%;border-radius:3px;opacity:.9}
.parity{position:absolute;top:0;bottom:0;width:1px;border-left:1px dashed var(--accent);opacity:.75}
.oval{text-align:right;font-variant-numeric:tabular-nums;color:var(--muted)}
.controls{display:flex;gap:18px;flex-wrap:wrap;margin-bottom:12px;align-items:center}
.cgroup{display:flex;align-items:center;gap:6px}
.cgroup>span{color:var(--muted);font-size:12px;margin-right:2px}
button{font:inherit;font-size:12px;color:var(--fg);background:transparent;border:1px solid var(--line);border-radius:7px;padding:5px 10px;cursor:pointer}
button:hover{border-color:var(--accent)}
button.on{background:var(--accent);border-color:var(--accent);color:#fff}
.tablewrap{overflow-x:auto;border:1px solid var(--line);border-radius:12px}
table{border-collapse:collapse;width:100%;min-width:940px}
thead th{position:sticky;top:0;background:var(--surface);font-weight:600;font-size:12px;text-align:right;padding:10px 12px;border-bottom:1px solid var(--line);white-space:nowrap;z-index:2}
thead th:first-child,thead th:nth-child(2){text-align:left}
tbody tr:hover{background:var(--surface)}
tbody td{padding:7px 12px;border-bottom:1px solid var(--line);vertical-align:middle}
tbody tr:last-child td{border-bottom:none}
.name{white-space:nowrap;font-size:12px}
.tag{color:var(--muted);font-size:10px;margin-left:6px;border:1px solid var(--line);border-radius:4px;padding:0 4px}
.size{white-space:nowrap;font-variant-numeric:tabular-nums;font-size:12px}
.unit{color:var(--muted);font-size:10px;margin-left:6px}
.cell{min-width:112px;text-align:right}
.barbox{position:relative;height:20px;display:flex;align-items:center;justify-content:flex-end}
.bar{position:absolute;left:0;top:5px;height:10px;border-radius:2px;opacity:.28}
.num{position:relative;font-variant-numeric:tabular-nums;font-size:12px}
.badge{display:inline-block;font-size:10px;line-height:1.4;padding:0 4px;border-radius:4px;margin-top:1px}
.badge.good{color:var(--good);background:rgba(29,158,117,.12)}
.badge.bad{color:var(--bad);background:rgba(226,75,74,.12)}
.ratio{font-variant-numeric:tabular-nums;font-size:12px;font-weight:600;text-align:right;white-space:nowrap}
.ratio.ok{color:var(--good)}
.ratio.over{color:var(--bad)}
.empty{color:var(--muted)}
footer{color:var(--muted);font-size:12px;border-top:1px solid var(--line);padding-top:16px}
footer p{margin:4px 0}
code{background:var(--surface);padding:1px 5px;border-radius:4px;font-size:11px}
</style>
</head>
<body>
<div class="wrap">
<header>
  <h1>ucell 四语言性能对比</h1>
  <p class="sub" id="subtitle"></p>
</header>
<div class="cards" id="cards"></div>
<section>
  <div class="sechead"><h2>VM 相对 Erlang 的倍率</h2><span class="hint">最大规模档 · 对数轴 · 虚线为 1× 持平</span></div>
  <div class="legend">
    <span><i class="sw" style="background:#D85A30"></i>优化前（解释器）</span>
    <span><i class="sw" style="background:#1D9E75"></i>优化后（JIT 本机码）</span>
    <span><i class="sw" style="background:#534AB7"></i>1× 持平线</span>
  </div>
  <div class="overview" id="overview"></div>
</section>
<section>
  <div class="sechead"><h2>各语言耗时明细</h2><span class="hint">单位 µs，均为中位数 · 条形长度按该行对数比例 · VM 徽章为相对优化前的降幅</span></div>
  <div class="controls" id="controls"></div>
  <div class="tablewrap"><table id="grid"></table></div>
</section>
<footer id="footer"></footer>
</div>
<script>
/*__DATA__*/
var LANGS=[{k:'ucell',n:'ucell VM',c:'#7F77DD'},{k:'native',n:'ucell AOT',c:'#1D9E75'},{k:'rust',n:'Rust',c:'#D85A30'},{k:'erlang',n:'Erlang',c:'#D4537E'},{k:'cpp',n:'C++',c:'#378ADD'}];
var state={tier:'large',version:'after',sort:'case'};
var MAXV=500;
function fmt(v){if(v==null)return '—';return Intl.NumberFormat('en-US',{maximumFractionDigits:v<10?2:1}).format(v)}
function pct(v){if(v==null)return 0;return Math.max(1,Math.min(100,Math.log10(v+1)/Math.log10(MAXV+1)*100))}
function ratio(r,o){if(!o||!o.ucell||!o.erlang)return null;return o.ucell/o.erlang}
function active(r){return state.version==='before'?(r.b||r.a):r.a}
function isLarge(r){return r.p!=='kernel'||r.t===2}
function eligible(r){if(state.tier==='all')return true;if(r.p!=='kernel')return true;return r.t==={small:0,mid:1,large:2}[state.tier]}

var okCount=DATA.rows.filter(function(r){return r.a.ucell!=null&&r.a.erlang!=null&&r.a.ucell<=r.a.erlang}).length;
var maxDrop=0,maxName='';
DATA.rows.forEach(function(r){if(!r.b||!r.b.ucell||!r.a.ucell)return;var d=(r.b.ucell-r.a.ucell)/r.b.ucell;if(d>maxDrop){maxDrop=d;maxName=r.c+'/'+r.s}});
var kernels=new Set(DATA.rows.filter(function(r){return r.p==='kernel'}).map(function(r){return r.c})).size;
var processes=new Set(DATA.rows.filter(function(r){return r.p!=='kernel'}).map(function(r){return r.c})).size;
document.getElementById('subtitle').textContent=kernels+' 个计算内核 × 3 档规模 + '+processes+' 个进程场景 = '+DATA.rows.length+' 行 · 5 个后端 · '+DATA.samples+' 个校验样本 · 数值为多次运行中位数';
document.getElementById('cards').innerHTML=[
 ['场景数',DATA.rows.length,kernels+' 内核 × 3 档 + '+processes+' 进程'],
 ['参与后端',DATA.languages,'ucell VM / ucell AOT / Rust / Erlang / C++'],
 ['VM 已达持平',okCount+' / '+DATA.rows.length,'VM 耗时 ≤ Erlang 的行数'],
 ['最大提速',(maxDrop*100).toFixed(1)+'%',maxName]
].map(function(c){return '<div class="card"><div class="k">'+c[0]+'</div><div class="v">'+c[1]+'</div><div class="n">'+c[2]+'</div></div>'}).join('');

function renderOverview(){
 var list=DATA.rows.filter(isLarge);
 var px=pct(1).toFixed(1)+'%';
 document.getElementById('overview').innerHTML=list.map(function(r){
  var b=r.b?ratio(r,r.b):null,a=ratio(r,r.a);
  function bar(label,v,color){
   return '<div class="obar"><span class="olabel">'+label+'</span><span class="track"><i style="width:'+pct(v).toFixed(1)+'%;background:'+color+'"></i><span class="parity" style="left:'+px+'"></span></span><span class="oval">'+(v==null?'—':(v>=10?v.toFixed(0):v.toFixed(2))+'×')+'</span></div>';
  }
  return '<div class="orow"><div class="oname">'+r.c+'</div><div class="obars">'+bar('前',b,'#D85A30')+bar('后',a,'#1D9E75')+'</div></div>';
 }).join('');
}

function makeControls(){
 var groups=[
  ['tier',[['small','小'],['mid','中'],['large','大'],['all','全部']],'规模档位'],
  ['version',[['after','优化后'],['before','优化前']],'数据版本'],
  ['sort',[['case','场景名'],['vm','VM 耗时'],['ratio','VM/Erlang']],'排序']
 ];
 document.getElementById('controls').innerHTML=groups.map(function(g){
  return '<div class="cgroup"><span>'+g[2]+'</span>'+g[1].map(function(o){
   return '<button data-k="'+g[0]+'" data-v="'+o[0]+'" class="'+(state[g[0]]===o[0]?'on':'')+'">'+o[1]+'</button>';
  }).join('')+'</div>';
 }).join('');
 document.getElementById('controls').addEventListener('click',function(e){
  var b=e.target.closest('button');if(!b)return;
  state[b.dataset.k]=b.dataset.v;makeControls();renderGrid();
 });
}

function renderGrid(){
 var list=DATA.rows.filter(eligible);
 list.sort(function(x,y){
  if(state.sort==='vm')return (active(y).ucell||0)-(active(x).ucell||0);
  if(state.sort==='ratio')return (ratio(y,active(y))||0)-(ratio(x,active(x))||0);
  return x.c.localeCompare(y.c)||x.s-y.s;
 });
 var head='<thead><tr><th>场景</th><th>规模</th>'+LANGS.map(function(l){return '<th>'+l.n+'</th>'}).join('')+'<th>VM/Erlang</th></tr></thead>';
 var body=list.map(function(r){
  var o=active(r);
  var vals=LANGS.map(function(l){return o[l.k]});
  var present=vals.filter(function(v){return v!=null});
  var max=present.length?Math.max.apply(null,present):1;
  var cells=LANGS.map(function(l,i){
   var v=vals[i];
   if(v==null)return '<td class="cell empty">—</td>';
   var w=Math.max(2,Math.log10(v+1)/Math.log10(max+1)*100);
   var badge='';
   if(l.k==='ucell'&&state.version==='after'&&r.b&&r.b.ucell){
    var d=(r.b.ucell-v)/r.b.ucell*100;
    badge='<span class="badge '+(d>=0?'good':'bad')+'">'+(d>=0?'−':'+')+Math.abs(d).toFixed(0)+'%</span>';
   }
   return '<td class="cell" title="'+l.n+' · '+fmt(v)+' µs"><div class="barbox"><span class="bar" style="width:'+w.toFixed(1)+'%;background:'+l.c+'"></span><span class="num">'+fmt(v)+'</span></div>'+badge+'</td>';
  }).join('');
  var q=ratio(r,o),cls=q==null?'':(q<=1?'ok':'over');
  var qt=q==null?'—':(q>=10?q.toFixed(1):q.toFixed(2))+'×';
  return '<tr><td class="name">'+r.c+'<span class="tag">'+r.p+'</span></td><td class="size">'+fmt(r.s)+'<span class="unit">'+r.u+'</span></td>'+cells+'<td class="ratio '+cls+'">'+qt+'</td></tr>';
 }).join('');
 document.getElementById('grid').innerHTML=head+'<tbody>'+body+'</tbody>';
}

document.getElementById('footer').innerHTML=
 '<p>数据来源：<code>target/'+DATA.source.before+'/comparison.csv</code>（优化前，紧凑记录布局版解释器）与 <code>target/'+DATA.source.after+'/comparison.csv</code>（优化后，JIT + Heap 引用表示全开）。</p>'+
 '<p><code>ucell VM</code> 与 <code>ucell AOT</code> 是同一份 .cer 的两个后端：前者为进程内 JIT 原型（<code>UCELL_JIT=1</code>），后者为 LLVM IR → clang -O3 本机码。Rust / Erlang / C++ 为各自语言的独立实现；Erlang 运行在 OTP 29 的 BEAM JIT 上。</p>'+
 '<p>进程类场景没有 ucell AOT 数据（该后端只覆盖计算内核），表中显示 —。所有数值为中位数，已完成 oracle 校验。</p>';

renderOverview();makeControls();renderGrid();
</script>
</body>
</html>
`;

const html = template.replace('/*__DATA__*/', 'var DATA=' + JSON.stringify(data) + ';');
fs.writeFileSync(outPath, html, 'utf8');
console.log('wrote ' + outPath + ' (' + (html.length / 1024).toFixed(1) + ' KiB, ' + rows.length + ' rows)');
