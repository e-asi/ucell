#include <algorithm>
#include <array>
#include <chrono>
#include <cstdint>
#include <cstdlib>
#include <iostream>
#include <numeric>
#include <stdexcept>
#include <string>
#include <string_view>
#include <vector>

using Word = std::uint64_t;
using Clock = std::chrono::steady_clock;
using Timings = std::array<Word, 5>;

struct Record {
    Word id;
    Word value;
    Word generation;
};

static Word digest(const Record& row) {
    return row.id + 3 * row.value + 11 * row.generation;
}

static Word elapsed(Clock::time_point start) {
    return std::chrono::duration_cast<std::chrono::nanoseconds>(Clock::now() - start).count();
}

static Timings record_vector(Word size) {
    std::vector<Record> records;
    records.reserve(size);
    const Word expected = 7 * size * (size + 1) / 2;

    auto start = Clock::now();
    for (Word id = 1; id <= size; ++id) records.push_back({id, 2 * id, 0});
    const Record* volatile occupied = records.data();
    const auto insert = elapsed(start);

    start = Clock::now();
    const auto* filled = occupied;
    Word total = 0;
    for (Word i = 0; i < size; ++i) total += digest(filled[i]);
    const auto read = elapsed(start);
    if (total != expected || records.size() != size) throw std::runtime_error("invalid read");

    start = Clock::now();
    for (auto& row : records) {
        row.value += 5;
        ++row.generation;
    }
    occupied = records.data();
    const auto update = elapsed(start);

    start = Clock::now();
    const auto* updated = occupied;
    total = std::accumulate(updated, updated + records.size(), Word{0},
                            [](Word sum, const Record& row) { return sum + digest(row); });
    const auto traverse = elapsed(start);
    if (total != expected + 26 * size || records.size() != size) throw std::runtime_error("invalid traversal");
    for (Word i = 0; i < size; ++i) {
        const auto& row = records[i];
        if (row.id != i + 1 || row.value != 2 * (i + 1) + 5 || row.generation != 1)
            throw std::runtime_error("invalid update");
    }

    start = Clock::now();
    for (Word i = 0; i < size; ++i) {
        // Observe each removed value, as the Rust pop loop does.
        volatile Word removed_id = records.back().id;
        (void)removed_id;
        records.pop_back();
    }
    const auto remove = elapsed(start);
    if (!records.empty()) throw std::runtime_error("invalid deletion");
    return {insert, read, update, traverse, remove};
}

static void print_stats(std::string_view operation, std::vector<Word>& samples) {
    std::sort(samples.begin(), samples.end());
    const auto count = samples.size();
    const auto sum = std::accumulate(samples.begin(), samples.end(), Word{0});
    const auto percentile = [&](Word rank) { return samples[(count * rank + 99) / 100 - 1]; };
    const auto rate = sum ? std::to_string(1'000'000'000 * count / sum) : "null";
    std::cout << "{\"operation\":\"" << operation << "\",\"count\":" << count
              << ",\"wall_ns\":" << sum << ",\"min_ns\":" << samples.front()
              << ",\"max_ns\":" << samples.back() << ",\"avg_ns\":" << sum / count
              << ",\"p50_ns\":" << percentile(50) << ",\"p90_ns\":" << percentile(90)
              << ",\"p95_ns\":" << percentile(95) << ",\"p99_ns\":" << percentile(99)
              << ",\"ops_per_second\":" << rate << "}\n";
}

int main(int argc, char** argv) {
    if (argc != 3) return EXIT_FAILURE;
    const auto repetitions = std::stoull(argv[1]);
    const auto size = std::stoull(argv[2]);
    if (repetitions < 1 || repetitions > 10000 || size < 1 || size > 65536) return EXIT_FAILURE;

    for (int i = 0; i < 4; ++i) record_vector(size);
    std::array<std::vector<Word>, 5> samples;
    for (auto& phase : samples) phase.reserve(repetitions);
    for (Word i = 0; i < repetitions; ++i) {
        const auto times = record_vector(size);
        for (std::size_t phase = 0; phase < times.size(); ++phase) samples[phase].push_back(times[phase]);
    }
    const std::array operations{"insert", "read", "update", "traverse", "delete"};
    for (std::size_t phase = 0; phase < operations.size(); ++phase) print_stats(operations[phase], samples[phase]);
}
