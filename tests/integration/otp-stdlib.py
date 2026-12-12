"""Run public Cel I/O and persistence contracts against loopback and a fresh I/O root."""
import argparse
import json
import socketserver
import subprocess
import tempfile
import threading
import time
from contextlib import ExitStack
from pathlib import Path


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("cel", type=Path)
    cel = parser.parse_args().cel.resolve()
    with tempfile.TemporaryDirectory() as scratch:
        root = Path(scratch)

        def command(source):
            (root / "main.cer").write_text(source, encoding="utf8")
            return [str(cel), "run", str(root / "main.cer"), "--io-root", str(root), "--json"]

        def check(source, label):
            run = subprocess.run(command(source), capture_output=True, text=True, timeout=45)
            doc = json.loads(run.stdout)
            if run.returncode or doc["result"]["value"] != {"variant": "Ok", "value": True}:
                raise AssertionError(f"{label}: {doc}")
            print(label, flush=True)

        for pattern, args, message in [
            ("~", "[]", "incomplete format directive"),
            ("~x", "[]", "unknown format directive"),
            ("~p", "[]", "too few format arguments"),
            ("ok", "[1]", "too many format arguments"),
            ("~s", "[3]", "invalid argument"),
        ]:
            source = f'main(): String -> io_lib:format("{pattern}", {args}).'
            run = subprocess.run(command(source), capture_output=True, text=True, timeout=30)
            doc = json.loads(run.stdout)
            if not run.returncode or message not in str(doc["diagnostics"]):
                raise AssertionError((source, doc))
        print("format errors and argument counts", flush=True)

        check("""main(): Result<bool,String> ->
            _ = filelib:ensure_dir("files/report")?,
            f = file:open("files/report", 'read_write')?,
            _ = io:format(io::Device::File(clone(f)), "~s:~p~n", ["row",{3,true}])?,
            _ = file:position(clone(f), 0)?,
            line = file:read_line(clone(f))?,
            eof = file:read(clone(f), 1)?,
            _ = file:sync(clone(f))?,
            closed = file:close(clone(f))?,
            closed_again = file:close(f)?,
            _ = file:rename("files/report","files/report.txt")?,
            found = filelib:wildcard("files/*.txt")?,
            denied = file:open("../escape",'write'),
            _ = file:delete("files/report.txt")?, _ = file:del_dir("files")?,
            Ok(crypto:hash_equals(line ?? <<>>,binary:from_utf8("row:{3, true}\\n"))
               andalso option:is_none(eof) andalso closed andalso not closed_again
               andalso result:is_err(denied) andalso len(found)==1).""", "file lifecycle and I/O root")

        check("""main(): Result<bool,String> ->
            receiver = udp:open(0,"127.0.0.1")?, sender = udp:open(0,"127.0.0.1")?,
            {ip, port} = udp:sockname(receiver)?,
            _ = udp:send(sender,clone(ip),port,<<1,2,3>>)?,
            _ = udp:send(sender,clone(ip),port,<<>>)?,
            large = udp:recv(receiver,2,1000),
            {_,from,empty} = udp:recv(receiver,0,1000)?,
            {_,src} = udp:sockname(sender)?,
            timed = udp:recv(receiver,0,10),
            _ = udp:close(sender)?, _ = udp:close(receiver)?,
            Ok(result:is_err(large) andalso len(empty)==0 andalso from==src andalso result:is_err(timed)).""",
              "UDP datagram boundaries and timeout")

        check("""main(): Result<bool,String> ->
            f = file:open("events.log",'write')?,
            _ = logger:add_handler("disk",30,io::Device::File(clone(f)))?,
            fields = json:parse("{\\"task\\":7}")?, _ = logger:set_process_metadata(fields)?,
            low = logger:info("low"), high = logger:warning("item ~p",[42]),
            removed = logger:remove_handler("disk")?, _ = file:close(f)?,
            body = fs:read_text("events.log")?,
            Ok(low andalso high andalso removed andalso str:eq(body,"[WARN] [] item 42 {\\"task\\":7}\\n")).""",
              "log handler threshold and process metadata")

        class Server(socketserver.StreamRequestHandler):
            def handle(self):
                request = self.rfile.readline()
                while (header := self.rfile.readline()) and header != b"\r\n":
                    pass
                path = request.split()[1].decode()
                messages = {
                    "/chunk": b"100 Continue\r\n\r\nHTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n2\r\nab\r\n1\r\nc\r\n0\r\nX-Ok: yes\r\n\r\n",
                    "/fixed": b"200 OK\r\nContent-Length: 3\r\n\r\nabc",
                    "/eof": b"200 OK\r\n\r\nabc",
                    "/none": b"204 No Content\r\n\r\n",
                    "/short": b"200 OK\r\nContent-Length: 5\r\n\r\nabc",
                    "/limit": b"200 OK\r\nContent-Length: 524289\r\n\r\n",
                }
                self.wfile.write(b"HTTP/1.1 " + messages[path])

        with socketserver.TCPServer(("127.0.0.1", 0), Server) as server:
            threading.Thread(target=server.serve_forever, daemon=True).start()
            url = f"http://127.0.0.1:{server.server_address[1]}"
            for path in ("chunk", "fixed", "eof", "none", "short", "limit"):
                call = f'http_client:request("{url}/{path}")'
                body = '<<>>' if path == "none" else 'binary:from_utf8("abc")'
                code = f"Ok(result:is_err({call}))" if path in ("short","limit") else f"msg = {call}?, Ok(crypto:hash_equals(msg.body,{body}))"
                check(f"main(): Result<bool,String> -> {code}.", f"HTTP {path}")
            server.shutdown()

        # Publish the marker only after both write calls have returned. Killing
        # this child bypasses all VM and database destructors.
        writer = command("""main(): Result<bool,String> ->
            table = dets:open_file("rows.db",1)?,
            row = term:tuple_push(term:tuple_push(term:empty_tuple(),term:int(7))?,term:str("v"))?,
            _ = dets:insert(clone(table),row)?, _ = dets:sync(table)?,
            log = disk_log:open("events.db")?, _ = disk_log:log(log,term:int(42))?,
            _ = fs:write_text("ready","yes")?, time:sleep_ms(30000), Ok(true).""")
        with subprocess.Popen(writer, stdout=subprocess.PIPE, stderr=subprocess.PIPE, text=True) as child:
            try:
                deadline = time.monotonic() + 30
                while not (root / "ready").exists():
                    if child.poll() is not None or time.monotonic() > deadline:
                        raise AssertionError(f"writer did not commit: {child.poll()}")
                    time.sleep(.05)
            finally:
                child.kill()
                stdout, stderr = child.communicate(timeout=10)
                if stdout:
                    print(stdout, flush=True)
        check("""main(): Result<bool,String> ->
            table = dets:open_file("rows.db",1)?, found = dets:lookup(clone(table),term:int(7))?,
            removed = dets:delete(clone(table),term:int(7))?,
            gone = dets:lookup(clone(table),term:int(7))?, _ = dets:close(table)?,
            log = disk_log:open("events.db")?, item = disk_log:read(clone(log),0)?,
            next = disk_log:log(clone(log),term:int(43))?, _ = disk_log:close(log)?,
            Ok(option:is_some(found) andalso removed andalso option:is_none(gone) andalso next==1
               andalso (term:as_int(item ?? term:nil()) ?? 0)==42).""", "DETS and disk_log reopen after abrupt exit")


        rpc_loopback(root, cel)
        pg_loopback(root, cel)


def rpc_loopback(root, cel):
    """Start the acceptor and connector together. Bootstrap waits for its peer."""
    (root / "entry.cer").write_text("import erpc; main(): bool -> true.")
    (root / "demo.cer").write_text("module demo. export [add/2]. add(a:i64,b:i64): i64 -> a+b.")
    (root / "client.cer").write_text("""main(): Result<bool,String> ->
        args: Vec<Term> = vec:new(), vec:push(args,term:int(8)), vec:push(args,term:int(3)),
        value = erpc:call("beta@127.0.0.1",'demo','add',clone(args),4000)?,
        denied = erpc:call("beta@127.0.0.1",'demo','forbidden',args,4000),
        Ok(result:is_err(denied) andalso (term:as_int(value) ?? 0)==11).""")

    run_pair(root, cel, ["--actor","erpc::Endpoint","--export","cel.erpc","--export-handler","Invoke",
                         "--max-requests","2"], ["demo:add/2"], "two-node erpc result and denied export")


def pg_loopback(root, cel):
    actor = """actor Rooms {
        Join(): Result<u64,String> ->
            _ = pg:start('rooms')?, id = sys:self_id()?,
            pids: Vec<u64> = vec:new(), vec:push(pids,id), vec:push(pids,id),
            _ = pg:join('rooms',"a",pids)?, Ok(id).
        Leave(): Result<bool,String> -> id = sys:self_id()?, pg:leave('rooms',"a",id).
        Done(): bool -> true.
    }
    """
    (root / "entry.cer").write_text(actor)
    (root / "client.cer").write_text(actor + """
    await_size(n:u64): Result<Vec<{String,u64,u64}>,String> ->
        deadline = time:monotonic_ms()+4000,
        xs = pg:get_members('rooms',"a")?,
        while len(xs)!=n andalso time:monotonic_ms()<deadline {
            time:sleep_ms(20); xs=pg:get_members('rooms',"a")?;
        },
        if len(xs)!=n -> return Err(io_lib:format("expected ~B members, saw ~p",[n,xs])); end,
        Ok(xs).
    main(): Result<bool,String> ->
        _ = pg:start('rooms')?, {watch,snapshot}=pg:monitor('rooms',"a")?,
        peer=remote(Rooms,"beta@127.0.0.1","rooms")?,
        r=remote_request(peer,Rooms::Join()),
        join=receive(r,Rooms::Join,3000)?, id=case join of Some(Ok(n))->n; _->return Err("join"); end,
        xs=await_size(2)?, {owner,epoch,remote_id}=clone(xs[0]),
        local=pg:get_local_members('rooms',"a")?,
        r2=remote_request(peer,Rooms::Leave()), _=receive(r2,Rooms::Leave,3000)?,
        one=await_size(1)?,
        r3=remote_request(peer,Rooms::Done()), _=receive(r3,Rooms::Done,3000)?,
        _=await_size(0)?,
        joined:u64=0, left:u64=0, item=pg:poll(watch)?,
        while option:is_some(clone(item)) {
            case item of
                Some(change) -> {kind,_,_,n}=change, if kind=="join" -> joined+=n; _ -> left+=n end;
                None -> {}
            end;
            item=pg:poll(watch)?;
        },
        _=pg:demonitor(watch)?,
        Ok(len(snapshot)==0 andalso len(local)==0 andalso len(one)==1 andalso owner=="beta@127.0.0.1"
            andalso epoch>0 andalso remote_id==id andalso joined==2 andalso left==2).
    """)
    run_pair(root, cel, ["--actor","Rooms","--export","rooms","--export-handler","Join",
                         "--export-handler","Leave","--export-handler","Done","--max-requests","3"],
             [], "two-node pg duplicate membership, leave, monitor and disconnect")


def run_pair(root, cel, service, app_args, label):
    noded = cel.with_name("cel-noded" + cel.suffix)
    with ExitStack() as stack:
        def start(args):
            proc = subprocess.Popen(args, cwd=root, stdout=subprocess.PIPE,
                                    stderr=subprocess.STDOUT, text=True)
            def close():
                if proc.poll() is None:
                    proc.kill()
                proc.communicate(timeout=10)
            stack.callback(close)
            return proc

        discovery = start([noded, "--listen", "127.0.0.1:0"])
        line = discovery.stdout.readline()
        if "listening on " not in line:
            raise AssertionError(f"discovery startup: {line}")
        address = line.split("listening on ", 1)[1].split()[0]
        common = ["--local-dev", "--discovery", address]
        server = start([cel, "serve-node", "entry.cer", *service, "--node", "beta@127.0.0.1",
                        "--accept", "alpha@127.0.0.1", *common, "--", *app_args])
        client = start([cel, "run", "client.cer", "--node", "alpha@127.0.0.1",
                        "--connect", "beta@127.0.0.1", *common, "--json"])
        data, _ = client.communicate(timeout=60)
        if client.returncode or json.loads(data)["result"]["value"] != {"variant":"Ok","value":True}:
            server.kill()
            raise AssertionError(f"{label} client: {data}; server: {server.communicate()[0]}")
        print(label, flush=True)


if __name__ == "__main__":
    main()
