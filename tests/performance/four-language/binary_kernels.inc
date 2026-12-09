using Bytes = std::vector<std::uint8_t>;

static Bytes packet(std::uint16_t word) {
    const auto low = static_cast<std::uint8_t>(word);
    const auto high = static_cast<std::uint8_t>(word >> 8);
    return {202, 3, low, high, low, 201, 17};
}

static Word decode_packet(const Bytes& data) {
    // Observe a materialized packet before matching, as in the Rust fixture.
    const std::uint8_t* volatile input = data.data();
    const auto* bytes = input;
    if (data.size() != 7 || bytes[0] != 202 || bytes[1] != 3) return 0;
    return Word(bytes[2]) + Word(bytes[3]) * 256
        + Word(bytes[4]) * 3 + Word(bytes[5]) * 5 + Word(bytes[6]) * 7;
}

static Word binary_match(Word n, Word seed) {
    const Bytes packets[] = {packet(seed), {203, 3, 0, 0, 1, 201, 17},
                             packet(seed + 1), {202, 4, 0, 0, 1, 201, 17}};
    Word total = 0;
    for (Word i = 0; i < n; ++i) total += decode_packet(packets[(i + seed) & 3]);
    return total;
}

static Word digest_bytes(const Bytes& data) {
    Word total = data.size();
    const std::uint8_t* volatile input = data.data();
    const auto* bytes = input;
    for (Word i = 0; i < data.size(); ++i) total = mix(total, bytes[i]);
    return total;
}

static Word binary_construct(Word n, Word seed) {
    Word total = 0;
    for (Word i = 0; i < n; ++i) total = mix(total, digest_bytes(packet(i * 257 + seed)));
    return total;
}

static Word binary_append_byte(Word n, Word seed) {
    Bytes data;
    for (Word i = 0; i < n; ++i) data.push_back(static_cast<std::uint8_t>(i + seed));
    return digest_bytes(data);
}

static Word binary_append_chunk(Word n, Word seed) {
    Bytes data;
    for (Word i = 0; i < n; ++i) {
        const auto word = static_cast<std::uint16_t>(i * 257 + seed);
        const auto other = static_cast<std::uint16_t>(~word);
        const std::uint8_t chunk[] = {static_cast<std::uint8_t>(word),
                                      static_cast<std::uint8_t>(word >> 8),
                                      static_cast<std::uint8_t>(other >> 8),
                                      static_cast<std::uint8_t>(other)};
        data.insert(data.end(), chunk, chunk + 4);
    }
    return digest_bytes(data);
}

#define BINARY_KERNELS(X) X(binary_match) X(binary_construct) X(binary_append_byte) X(binary_append_chunk)
