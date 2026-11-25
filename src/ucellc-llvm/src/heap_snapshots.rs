use super::{reg, size, ty, CodegenError, Reg, Result, SumVariant, ValueShape, Writer};
use ucellc_mir::heap_codec::Prepared;
use ucellc_mir::nested::{defined_register_iter, Function, Op};

pub(super) fn is_snapshot_codec(name: &str) -> bool {
    name.starts_with("__ucell_heap_wire_pack_") || name.starts_with("__ucell_heap_wire_unpack_")
}

/// A function which only constructs ordinary byte buffers can use ordinary
/// RC throughout. Inputs, projections, calls and nested owners stay on the
/// general Binary path because they may carry a local Heap snapshot.
pub(super) fn only_fresh_binaries(f: &Function) -> bool {
    let binary = |r: Reg| f.kinds[r.0] == ValueShape::Binary;
    f.kinds.contains(&ValueShape::Binary)
        && f.kinds
            .iter()
            .all(|s| *s == ValueShape::Binary || s.is_copy_value())
        && !f.parameters.iter().copied().any(binary)
        && f.blocks.iter().flat_map(|b| &b.operations).all(|op| {
            !defined_register_iter(op).any(binary)
                || matches!(
                    op,
                    Op::BinaryNew { .. }
                        | Op::BinaryPush { .. }
                        | Op::BinaryConcat { .. }
                        | Op::Clone { .. }
                        | Op::Slice { .. }
                        | Op::Phi { .. }
                )
        })
}

impl Writer {
    /// Emit the successful local arm and leave the writer at the existing
    /// bounded codec fallback. Both arms initialize the same Result slot.
    pub(super) fn snapshot_arm(
        &mut self,
        name: &str,
        literal: &str,
        arg: Reg,
        output: &str,
    ) -> Result<Option<String>> {
        let plan = Prepared::new(name).map_err(CodegenError)?;
        let shape = plan.shape();
        if plan.operation_code() > 1
            || ucellc_mir::owned_boundary::contains_carrier(shape)
            || !matches!(size(shape), Ok(1..))
        {
            return Ok(None);
        }
        let result = plan.result_shape().unwrap();
        let ok = result
            .variant_slot(SumVariant::Ok)
            .map_err(|e| CodegenError(e.0))?;
        let payload_offset = ok.payload_offset.unwrap();
        let id = self.next;
        self.next += 1;
        let fallback = format!("heapwire{id}");
        let join = format!("heapjoin{id}");
        let fast = format!("heapsnapshot{id}");
        let packing = plan.operation_code() == 0;
        let node = if packing {
            let site = format!("{literal}.site");
            self.literals
                .push(format!("{site} = private global ptr null, align 8"));
            let node = self.temp();
            let valid = self.temp();
            self.line(format!(
                "{node} = call ptr @ucell_heap_alloc_site_v1(ptr {site}, ptr {literal}, i64 {})",
                name.len()
            ));
            self.line(format!("{valid} = icmp ne ptr {node}, null"));
            self.line(format!("br i1 {valid}, label %{fast}, label %{fallback}"));
            node
        } else {
            let node = reg(arg);
            let address = self.temp();
            let local = self.temp();
            self.line(format!("{address} = ptrtoint ptr {node} to i64"));
            self.line(format!("{local} = icmp sgt i64 {address}, 0"));
            self.line(format!(
                "br i1 {local}, label %heapheader{id}, label %{fallback}"
            ));
            self.label(format!("heapheader{id}"));
            let rc = self.temp();
            let marked = self.temp();
            self.line(format!("{rc} = load i64, ptr {node}, align 8"));
            self.line(format!("{marked} = icmp slt i64 {rc}, 0"));
            self.line(format!(
                "br i1 {marked}, label %heaptype{id}, label %{fallback}"
            ));
            self.label(format!("heaptype{id}"));
            // The snapshot's prefix contains the immutable Plan pointer.
            // Its first 16 bytes are the portable schema digest.
            let prefix = self.byte_pointer(&node, "-16");
            let descriptor = self.temp();
            self.line(format!("{descriptor} = load ptr, ptr {prefix}, align 8"));
            let digest = format!("{literal}.digest");
            let bytes = plan
                .digest()
                .iter()
                .map(|b| format!("\\{b:02X}"))
                .collect::<String>();
            self.literals.push(format!(
                "{digest} = private unnamed_addr constant [16 x i8] c\"{bytes}\""
            ));
            let diff = self.temp();
            let same = self.temp();
            let enabled = self.temp();
            let valid = self.temp();
            self.line(format!(
                "{diff} = call i32 @memcmp(ptr {descriptor}, ptr {digest}, i64 16)"
            ));
            self.line(format!("{same} = icmp eq i32 {diff}, 0"));
            self.line(format!(
                "{enabled} = call zeroext i1 @ucell_heap_snapshot_enabled_v1()"
            ));
            self.line(format!("{valid} = and i1 {same}, {enabled}"));
            self.line(format!("br i1 {valid}, label %{fast}, label %{fallback}"));
            node
        };
        self.label(fast);
        self.line(format!(
            "call void @llvm.memset.p0.i64(ptr {output}, i8 0, i64 {}, i1 false)",
            size(result)?
        ));
        self.line(format!("store i8 {}, ptr {output}, align 1", ok.tag));
        let payload = self.byte_pointer(output, &payload_offset.to_string());
        let data = self.byte_pointer(&node, "24");
        let value_ty = ty(shape)?;
        let value = if packing {
            let value = reg(arg);
            if *shape == ValueShape::Bool {
                let byte = self.temp();
                self.line(format!("{byte} = zext i1 {value} to i8"));
                self.line(format!("store i8 {byte}, ptr {data}, align 1"));
            } else {
                self.line(format!("store {value_ty} {value}, ptr {data}, align 1"));
            }
            self.line(format!("store ptr {node}, ptr {payload}, align 1"));
            value
        } else {
            let value = self.temp();
            self.line(format!("{value} = load {value_ty}, ptr {data}, align 1"));
            self.line(format!("store {value_ty} {value}, ptr {payload}, align 1"));
            value
        };
        self.manage_value(shape, &value, true)?;
        self.line(format!("br label %{join}"));
        self.label(fallback);
        Ok(Some(join))
    }
}
