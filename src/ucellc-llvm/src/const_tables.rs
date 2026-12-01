//! Read-only LLVM data and lookup functions. No process registry dependency.
use super::{CodegenError,Result,fail,size};
use std::fmt::Write;
use ucellc_mir::const_table::{ConstTable,Storage};
use ucellc_mir::sum_layout::{Value,ValueShape};
const MAX_BYTES:usize=128*1024*1024;
const HASH_MULT:u64=0xff51afd7ed558ccd;
const FNV_OFFSET:u64=14695981039346656037;
const FNV_PRIME:u64=1099511628211;
fn hash(key:u64)->u64{let x=(key^(key>>33)).wrapping_mul(HASH_MULT);x^(x>>33)}
fn atom_hash(s:&str)->u64{s.as_bytes().iter().fold(FNV_OFFSET,|h,b|(h^u64::from(*b)).wrapping_mul(FNV_PRIME))}
fn array(out:&mut String,name:&str,values:&[u64]){
    let len=values.len();
    let _=write!(out,"@.{name} = private unnamed_addr constant [{len} x i64] [");
    for (i,value) in values.iter().enumerate(){
        if i!=0{out.push_str(", ");}
        let _=write!(out,"i64 {value}");
    }
    out.push_str("], align 8\n");
}
fn bytes(out:&mut String,name:&str,value:&[u8]){
    let _=write!(out,"@.{name} = private unnamed_addr constant [{} x i8] c\"",value.len());
    for b in value{let _=write!(out,"\\{b:02X}");}
    out.push_str("\", align 1\n");
}
fn sparse_slots(entries:&[(u64,u64)])->Result<(Vec<u64>,Vec<u64>)>{
    let mut cap=entries.len().saturating_mul(2).max(2).checked_next_power_of_two().ok_or_else(||CodegenError("constant table slot overflow".into()))?;
    loop{
        if cap>8_388_608{return fail("constant table hash storage exceeds native budget");}
        let mut keys=vec![0;cap];let mut rows=vec![0;cap];
        let mut complete=true;
        for &(key,row) in entries{
            let mut slot=hash(key) as usize&(cap-1);
            let mut probes=0;
            while rows[slot]!=0&&probes<64{slot=(slot+1)&(cap-1);probes+=1;}
            if rows[slot]!=0{complete=false;break;}
            keys[slot]=key;rows[slot]=row;
        }
        if complete{return Ok((keys,rows));}
        cap=cap.checked_mul(2).ok_or_else(||CodegenError("constant table hash storage overflow".into()))?;
    }
}
fn emit_sparse(out:&mut String,name:&str,entries:&[(u64,u64)],atoms:bool)->Result<()>{
    let (keys,rows)=sparse_slots(entries)?;
    array(out,&format!("{name}.keys"),&keys);
    array(out,&format!("{name}.rows"),&rows);
    if atoms{
        let _=writeln!(out,"define private i64 @.{name}.lookup(ptr %keybytes, i64 %keylen) {{");
        out.push_str("entry:\n  br label %hashloop\nhashloop:\n");
        let _=writeln!(out,"  %h = phi i64 [ {FNV_OFFSET}, %entry ], [ %newh, %hashbody ]");
        out.push_str("  %at = phi i64 [ 0, %entry ], [ %nextat, %hashbody ]\n  %more = icmp ult i64 %at, %keylen\n  br i1 %more, label %hashbody, label %hashdone\nhashbody:\n  %bp = getelementptr i8, ptr %keybytes, i64 %at\n  %b = load i8, ptr %bp, align 1\n  %bw = zext i8 %b to i64\n  %mixed = xor i64 %h, %bw\n");
        let _=writeln!(out,"  %newh = mul i64 %mixed, {FNV_PRIME}");
        out.push_str("  %nextat = add i64 %at, 1\n  br label %hashloop\nhashdone:\n  %key = add i64 %h, 0\n");
    }else{let _=writeln!(out,"define private i64 @.{name}.lookup(i64 %key) {{\nentry:");}
    out.push_str("  %shift = lshr i64 %key, 33\n  %mix = xor i64 %key, %shift\n");
    let _=writeln!(out,"  %mul = mul i64 %mix, {HASH_MULT}");
    out.push_str("  %shift2 = lshr i64 %mul, 33\n  %hash = xor i64 %mul, %shift2\n");
    let mask=keys.len()-1;
    let _=writeln!(out,"  %initial = and i64 %hash, {mask}\n  br label %probe\nprobe:\n  %slot = phi i64 [ %initial, %{} ], [ %next, %advance ]",if atoms{"hashdone"}else{"entry"});
    let _=writeln!(out,"  %rp = getelementptr i64, ptr @.{name}.rows, i64 %slot\n  %row = load i64, ptr %rp, align 8\n  %empty = icmp eq i64 %row, 0\n  br i1 %empty, label %miss, label %compare\ncompare:\n  %kp = getelementptr i64, ptr @.{name}.keys, i64 %slot\n  %candidate = load i64, ptr %kp, align 8\n  %same = icmp eq i64 %candidate, %key");
    if atoms{
        out.push_str("  br i1 %same, label %checklen, label %advance\nchecklen:\n");
        let _=writeln!(out,"  %lp = getelementptr i64, ptr @.{name}.keylengths, i64 %row\n  %len = load i64, ptr %lp, align 8\n  %samelen = icmp eq i64 %len, %keylen\n  br i1 %samelen, label %checkbytes, label %advance\ncheckbytes:\n  %op = getelementptr i64, ptr @.{name}.keyoffsets, i64 %row\n  %off = load i64, ptr %op, align 8\n  %other = getelementptr i8, ptr @.{name}.keybytes, i64 %off\n  %cmp = call i32 @memcmp(ptr %keybytes, ptr %other, i64 %keylen)\n  %equal = icmp eq i32 %cmp, 0\n  br i1 %equal, label %hit, label %advance");
    }else{out.push_str("  br i1 %same, label %hit, label %advance\n");}
    let _=writeln!(out,"advance:\n  %inc = add i64 %slot, 1\n  %next = and i64 %inc, {mask}\n  br label %probe\nhit:\n  ret i64 %row\nmiss:\n  ret i64 0\n}}");
    Ok(())
}
pub(super) fn emit(name:&str,table:&ConstTable)->Result<String>{
    if !name.starts_with(ucellc_mir::const_table::PREFIX)||!name.bytes().all(|b|b.is_ascii_alphanumeric()||b==b'_'){return fail("invalid constant table symbol");}
    let mut out=String::new();
    let mut values=vec![table.default.as_ref()];
    match &table.storage{
        Storage::Dense{min,entries}=>{
            let mut indices=Vec::with_capacity(entries.len());
            for value in entries{
                if let Some(value)=value{indices.push(values.len() as u64);values.push(Some(value));}
                else{indices.push(0);}
            }
            array(&mut out,&format!("{name}.rows"),&indices);
            let min=*min as u64;let len=indices.len();
            let _=writeln!(out,"define private i64 @.{name}.lookup(i64 %key) {{\nentry:\n  %idx = sub i64 %key, {min}\n  %inside = icmp ult i64 %idx, {len}\n  br i1 %inside, label %hit, label %miss\nhit:\n  %rp = getelementptr i64, ptr @.{name}.rows, i64 %idx\n  %row = load i64, ptr %rp, align 8\n  ret i64 %row\nmiss:\n  ret i64 0\n}}");
        }
        Storage::SparseInt(map)=>{
            let mut ordered=map.iter().collect::<Vec<_>>();ordered.sort_unstable_by_key(|(key,_)|**key);
            let mut entries=Vec::with_capacity(ordered.len());
            for (&key,value) in ordered{entries.push((key as u64,values.len() as u64));values.push(Some(value));}
            emit_sparse(&mut out,name,&entries,false)?;
        }
        Storage::Atoms(map)=>{
            let mut ordered=map.iter().collect::<Vec<_>>();ordered.sort_unstable_by(|a,b|a.0.as_str().cmp(b.0.as_str()));
            let mut entries=Vec::new();let mut key_bytes=Vec::new();let mut offsets=vec![0];let mut lengths=vec![0];
            for (key,value) in ordered{
                entries.push((atom_hash(key.as_str()),values.len() as u64));values.push(Some(value));
                offsets.push(key_bytes.len() as u64);lengths.push(key.len() as u64);key_bytes.extend_from_slice(key.as_bytes());
                if key_bytes.len()>MAX_BYTES{return fail("constant atom table exceeds native byte budget");}
            }
            if key_bytes.is_empty(){key_bytes.push(0);}
            array(&mut out,&format!("{name}.keyoffsets"),&offsets);array(&mut out,&format!("{name}.keylengths"),&lengths);
            bytes(&mut out,&format!("{name}.keybytes"),&key_bytes);emit_sparse(&mut out,name,&entries,true)?;
        }
    }
    if matches!(table.result_shape,ValueShape::HeapText|ValueShape::Atom){
        let mut offsets=Vec::new();let mut lengths=Vec::new();let mut data=Vec::new();
        for v in values{
            let s=match v{Some(Value::Text(s))=>s.as_str(),Some(Value::Atom(s))=>s.as_ref(),None=>"",_=>return fail("invalid constant text row")};
            offsets.push(data.len() as u64);lengths.push(s.len() as u64);
            if data.len().saturating_add(s.len())>MAX_BYTES{return fail("constant value table exceeds native byte budget");}
            data.extend_from_slice(s.as_bytes());
        }
        if data.is_empty(){data.push(0);}
        array(&mut out,&format!("{name}.offsets"),&offsets);array(&mut out,&format!("{name}.lengths"),&lengths);bytes(&mut out,&format!("{name}.values"),&data);
    }else{
        let width=size(&table.result_shape)?;
        let bytes_len=width.checked_mul(values.len()).ok_or_else(||CodegenError("constant row size overflow".into()))?;
        if bytes_len>MAX_BYTES{return fail("constant value table exceeds native byte budget");}
        let mut data=Vec::with_capacity(bytes_len);
        for v in values{
            if let Some(v)=v{data.extend(table.result_shape.encode(v).map_err(|e|CodegenError(e.0))?);}
            else{data.resize(data.len()+width,0);}
        }
        bytes(&mut out,&format!("{name}.values"),&data);
    }
    Ok(out)
}
