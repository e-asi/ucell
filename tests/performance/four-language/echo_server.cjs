'use strict';

const net = require('node:net');
const { workerData } = require('node:worker_threads');
const ready = new Int32Array(workerData.ready);
const expected = Buffer.from(workerData.payload);

const server = net.createServer({ allowHalfOpen: true }, socket => {
    const chunks = [];
    let length = 0;
    socket.setTimeout(5000, () => socket.destroy());
    socket.on('error', () => socket.destroy());
    socket.on('data', part => {
        length += part.length;
        if (length > expected.length) socket.destroy();
        else chunks.push(part);
    });
    socket.on('end', () => {
        const request = Buffer.concat(chunks);
        if (request.equals(expected)) socket.end(request);
        else socket.destroy();
    });
});

server.once('error', () => {
    Atomics.store(ready, 0, -1);
    Atomics.notify(ready, 0);
});
server.listen(0, '127.0.0.1', () => {
    Atomics.store(ready, 0, server.address().port);
    Atomics.notify(ready, 0);
});
