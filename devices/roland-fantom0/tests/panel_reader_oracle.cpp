// SPDX-License-Identifier: AGPL-3.0-or-later
//
// The C++ side of the panel reader's differential test (../rust/tests/panel_reader.rs): the same
// messages, maps and lifecycle events through devices/roland-fantom0/src/panel_reader.cpp,
// printed as lines the Rust test compares with its own. Nothing here touches a device: the reader
// reads a pipe or a socket the oracle itself serves.
//
// argv[1] is the mode:
//   reader <map>     stdin is records for a PanelReader on a pipe:
//                      'b' u32 len, bytes, u64 messages, u64 skipped, u64 unknown: write the bytes,
//                          then wait until the reader's counts reach those values.
//                      'm' u32 len, JSON: PanelMap::parse and PanelReader::setMap.
//                      'e' u64 messages, u64 skipped, u64 unknown: wait for the final counts, then
//                          close the pipe and let the reader end.
//                    Output: every PanelEvent (all fields, the input value's exact bits), every
//                    log line, and the three counts.
//   lifecycle <map> <socket>
//                    the reader's attach, no-holder, end, refused and reattach-reset lifecycle
//                    against a stand-in holder the oracle serves itself. Output as `reader`.
//   holder <map> <socket> <device>
//                    holdPanel on a stand-in device (a nonblocking pipe of messages and a
//                    doorbell pipe), a second holder refused, two readers attached and one
//                    detached, then the wait's error ending the holder. Output: each reader's
//                    events, logs and counts, the holder's status, and the holder's log.
#include "oscairn/panel_reader.h"

#include <atomic>
#include <cerrno>
#include <chrono>
#include <cstdint>
#include <cstdio>
#include <cstring>
#include <fcntl.h>
#include <fstream>
#include <functional>
#include <memory>
#include <mutex>
#include <sstream>
#include <string>
#include <thread>
#include <vector>

#include <sys/socket.h>
#include <sys/un.h>
#include <unistd.h>

using namespace oscairn;

namespace
{
    uint64_t bits(double d) { uint64_t u; std::memcpy(&u, &d, sizeof u); return u; }

    uint32_t readU32(const uint8_t* p) { return (uint32_t(p[0]) << 24) | (uint32_t(p[1]) << 16) | (uint32_t(p[2]) << 8) | p[3]; }
    uint64_t readU64(const uint8_t* p) { uint64_t v = 0; for(int i = 0; i < 8; ++i) v = (v << 8) | p[i]; return v; }

    bool readAll(void* out, size_t n) { return std::fread(out, 1, n, stdin) == n; }

    // argv[2] read whole; the map is the shipped file or a test map, so a refusal is the oracle's own failure.
    bool readMap(const char* path, PanelMap& m)
    {
        std::ifstream in(path, std::ios::binary);
        if(!in) { std::fprintf(stderr, "oracle: cannot read %s\n", path); return false; }
        std::ostringstream ss;
        ss << in.rdbuf();
        try { m = PanelMap::parse(ss.str()); }
        catch(const std::exception& e) { std::fprintf(stderr, "oracle: the map is refused: %s\n", e.what()); return false; }
        return true;
    }

    std::string hex(const std::string& s)
    {
        static const char digits[] = "0123456789abcdef";
        std::string out;
        for(unsigned char c : s) { out += digits[c >> 4]; out += digits[c & 15]; }
        return out;
    }

    void printEvent(const PanelEvent& e)
    {
        std::printf("event %02x%02x%02x%02x %d %u %lld %d %016llx %d", e.raw[0], e.raw[1], e.raw[2], e.raw[3], int(e.kind), e.id,
                    static_cast<long long>(e.value), int(e.input.kind), static_cast<unsigned long long>(bits(e.input.value)), int(e.chatter));
        if(e.navigation) std::printf(" 1 %d %d %d", int(e.navigation->action), e.navigation->pane, e.navigation->steps);
        else std::printf(" 0 0 0 0");
        std::printf(" %s\n", hex(e.control).c_str());
    }

    void printResult(const std::vector<PanelEvent>& events, const std::vector<std::string>& log, const PanelReader::Stats& stats)
    {
        for(const auto& e : events) printEvent(e);
        for(const auto& line : log) std::printf("log %s\n", line.c_str());
        std::printf("counts %llu %llu %llu\n", static_cast<unsigned long long>(stats.messages), static_cast<unsigned long long>(stats.skipped),
                    static_cast<unsigned long long>(stats.unknown));
    }

    bool waitStats(const PanelReader& reader, uint64_t messages, uint64_t skipped, uint64_t unknown)
    {
        for(int i = 0; i < 5000; ++i)
        {
            const auto s = reader.stats();
            if(s.messages >= messages && s.skipped >= skipped && s.unknown >= unknown) return true;
            std::this_thread::sleep_for(std::chrono::milliseconds(1));
        }
        return false;
    }

    int readerMode(const char* mapPath)
    {
        PanelMap map;
        if(!readMap(mapPath, map)) return 2;
        int fds[2];
        if(::pipe(fds) != 0) return 2;
        std::vector<PanelEvent> events;
        std::vector<std::string> log;
        PanelReader::Stats stats;
        {
            PanelReader reader(fds[0], map, [&](const PanelEvent& e) { events.push_back(e); }, [&](const std::string& line) { log.push_back(line); });
            for(;;)
            {
                uint8_t tag;
                if(!readAll(&tag, 1)) return 2;
                if(tag == 'b')
                {
                    uint8_t head[4];
                    if(!readAll(head, 4)) return 2;
                    const uint32_t n = readU32(head);
                    std::vector<uint8_t> bytes(n);
                    if(n && !readAll(bytes.data(), n)) return 2;
                    uint8_t tail[24];
                    if(!readAll(tail, 24)) return 2;
                    const uint64_t messages = readU64(tail), skipped = readU64(tail + 8), unknown = readU64(tail + 16);
                    size_t at = 0;
                    while(at < bytes.size())
                    {
                        const ssize_t w = ::write(fds[1], bytes.data() + at, bytes.size() - at);
                        if(w <= 0) return 2;
                        at += size_t(w);
                    }
                    if(!waitStats(reader, messages, skipped, unknown)) return 3;
                }
                else if(tag == 'm')
                {
                    uint8_t head[4];
                    if(!readAll(head, 4)) return 2;
                    const uint32_t n = readU32(head);
                    std::string text(n, '\0');
                    if(n && !readAll(text.data(), n)) return 2;
                    try { reader.setMap(PanelMap::parse(text)); }
                    catch(const std::exception& e) { std::fprintf(stderr, "oracle: map change refused: %s\n", e.what()); return 2; }
                }
                else if(tag == 'e')
                {
                    uint8_t tail[24];
                    if(!readAll(tail, 24)) return 2;
                    const uint64_t messages = readU64(tail), skipped = readU64(tail + 8), unknown = readU64(tail + 16);
                    if(!waitStats(reader, messages, skipped, unknown)) return 3;
                    std::this_thread::sleep_for(std::chrono::milliseconds(50));
                    ::close(fds[1]);
                    break;
                }
                else return 2;
            }
            stats = reader.stats();
        }
        ::close(fds[0]);
        printResult(events, log, stats);
        return 0;
    }

    struct Heard
    {
        std::mutex lock;
        std::vector<PanelEvent> events;
        std::vector<std::string> log;
        PanelReader::Stats stats;

        std::vector<std::string> logs()
        {
            std::lock_guard g(lock);
            return log;
        }
        bool waitLog(const std::function<bool(const std::vector<std::string>&)>& pred, int ms = 5000)
        {
            for(int i = 0; i < ms; ++i)
            {
                if(pred(logs())) return true;
                std::this_thread::sleep_for(std::chrono::milliseconds(1));
            }
            return false;
        }
        bool waitEvents(size_t n, int ms = 5000)
        {
            for(int i = 0; i < ms; ++i)
            {
                { std::lock_guard g(lock); if(events.size() >= n) return true; }
                std::this_thread::sleep_for(std::chrono::milliseconds(1));
            }
            return false;
        }
    };

    size_t countContaining(const std::vector<std::string>& lines, const std::string& what)
    {
        size_t n = 0;
        for(const auto& line : lines) if(line.find(what) != std::string::npos) ++n;
        return n;
    }

    int listenUnix(const std::string& path)
    {
        sockaddr_un a{};
        a.sun_family = AF_UNIX;
        if(path.size() >= sizeof a.sun_path) return -1;
        std::memcpy(a.sun_path, path.c_str(), path.size() + 1);
        const int fd = ::socket(AF_UNIX, SOCK_STREAM, 0);
        if(fd < 0) return -1;
        if(::bind(fd, reinterpret_cast<const sockaddr*>(&a), sizeof a) != 0 || ::listen(fd, 8) != 0) { ::close(fd); return -1; }
        return fd;
    }

    bool writeAll(int fd, const std::vector<uint8_t>& bytes)
    {
        size_t at = 0;
        while(at < bytes.size())
        {
            const ssize_t w = ::write(fd, bytes.data() + at, bytes.size() - at);
            if(w <= 0) return false;
            at += size_t(w);
        }
        return true;
    }

    // The FANTOM-07's analog message: kind 4, ID 9 (fader:1), a 12-bit value.
    std::vector<uint8_t> analog(int id, int value) { return {uint8_t(0x80 | 4), uint8_t(id & 0x7F), uint8_t((value >> 7) << 2 | (id >> 7)), uint8_t(value & 0x7F)}; }

    int lifecycleMode(const char* mapPath, const char* socket)
    {
        PanelMap map;
        if(!readMap(mapPath, map)) return 2;
        const std::string path(socket);
        ::unlink(path.c_str());
        Heard heard;
        PanelReader::Stats stats;
        int listener = -1;
        int c4 = -1;
        {
            PanelReader reader(path, map, [&](const PanelEvent& e) { std::lock_guard g(heard.lock); heard.events.push_back(e); },
                               [&](const std::string& line) { std::lock_guard g(heard.lock); heard.log.push_back(line); });
            // 1. No holder: said once, then tries again each second.
            if(!heard.waitLog([](const auto& l) { return countContaining(l, "no panel holder at ") == 1; })) return 4;
            // 2. A holder appears; the reader attaches after its pause and says so.
            listener = listenUnix(path);
            if(listener < 0) return 5;
            const int c1 = ::accept(listener, nullptr, nullptr);
            if(c1 < 0) return 5;
            if(!heard.waitLog([](const auto& l) { return countContaining(l, "attached to the panel holder at ") == 1; })) return 4;
            // 3. One message held: the connection is then held.
            if(!writeAll(c1, analog(9, 500))) return 5;
            if(!heard.waitEvents(1)) return 4;
            // 4. A message cut short by the connection ending; the partial bytes are dropped.
            if(!writeAll(c1, {0x84, 0x09})) return 5;
            ::close(c1);
            if(!heard.waitLog([](const auto& l) { return countContaining(l, "ended; attaching again") == 1; })) return 4;
            // 5. A second connection sends a complete message: the old partial bytes are not joined to it.
            const int c2 = ::accept(listener, nullptr, nullptr);
            if(c2 < 0) return 5;
            if(!heard.waitLog([](const auto& l) { return countContaining(l, "attached to the panel holder at ") == 2; })) return 4;
            if(!writeAll(c2, analog(9, 200))) return 5;
            if(!heard.waitEvents(2)) return 4;
            // 6. The holder ends the connection.
            ::close(c2);
            if(!heard.waitLog([](const auto& l) { return countContaining(l, "ended; attaching again") == 2; })) return 4;
            // 7. A holder that turns the reader away at once: said once.
            const int c3 = ::accept(listener, nullptr, nullptr);
            if(c3 < 0) return 5;
            ::close(c3);
            if(!heard.waitLog([](const auto& l) { return countContaining(l, "at once") == 1; })) return 4;
            // 8. Kept on the next try, a message says it attached, once.
            c4 = ::accept(listener, nullptr, nullptr);
            if(c4 < 0) return 5;
            if(!writeAll(c4, analog(9, 100))) return 5;
            if(!heard.waitEvents(3)) return 4;
            if(!heard.waitLog([](const auto& l) { return countContaining(l, "attached to the panel holder at ") == 4; })) return 4;
            stats = reader.stats();
            // The reader stops here, while the connection is still open: its end is not seen.
        }
        if(c4 >= 0) ::close(c4);
        ::close(listener);
        ::unlink(path.c_str());
        std::vector<PanelEvent> events;
        std::vector<std::string> log;
        {
            std::lock_guard g(heard.lock);
            events = heard.events;
            log = heard.log;
        }
        printResult(events, log, stats);
        return 0;
    }
    void printPrefixed(const char* tag, const std::vector<PanelEvent>& events, const std::vector<std::string>& log, const PanelReader::Stats& stats)
    {
        for(const auto& e : events)
        {
            std::printf("%s ", tag);
            printEvent(e);
        }
        for(const auto& line : log) std::printf("%s log %s\n", tag, line.c_str());
        std::printf("%s counts %llu %llu %llu\n", tag, static_cast<unsigned long long>(stats.messages), static_cast<unsigned long long>(stats.skipped),
                    static_cast<unsigned long long>(stats.unknown));
    }

    int holderMode(const char* mapPath, const char* socket, const char* device)
    {
        PanelMap map;
        if(!readMap(mapPath, map)) return 2;
        const std::string path(socket), devicePath(device);
        ::unlink(path.c_str());
        int data[2]{-1, -1}, bell[2]{-1, -1};
        if(::pipe(data) != 0 || ::pipe(bell) != 0) return 2;
        if(::fcntl(data[0], F_SETFL, O_NONBLOCK) != 0) return 2;
        Heard holder, heard1, heard2;
        auto note = [&](const std::string& line) {
            std::lock_guard g(holder.lock);
            holder.log.push_back(line);
        };
        PanelDevice seam;
        seam.patience = 200;
        seam.open = [note, d = data[0]](const std::string&, int flags) {
            note(((flags & O_ACCMODE) == O_RDWR ? "seam: open read-write " : "seam: open other ") + std::to_string(flags));
            return ::dup(d);
        };
        // The seam's wait reads one doorbell byte; signals are ignored here so every wake is rung.
        seam.wait = [b = bell[0]](int) {
            char c;
            ssize_t n;
            do
            {
                n = ::read(b, &c, 1);
            } while(n < 0 && errno == EINTR);
            if(n != 1) return -1;
            if(c == 's')
            {
                errno = EIO;
                return -1;
            }
            return 0;
        };
        int holderStatus = -1;
        std::thread holderThread([&] { holderStatus = holdPanel(devicePath, path, note, seam); });
        if(!holder.waitLog([](const auto& l) { return countContaining(l, "holding ") == 1; })) return 4;
        // A second holder on the same socket refuses before opening the device; its probe
        // connection reaches the first holder, which takes it in and reaps it as a reader gone.
        PanelDevice secondSeam = seam;
        secondSeam.open = [note, d = data[0]](const std::string&, int) {
            note("second: open");
            return ::dup(d);
        };
        if(holdPanel(devicePath, path, note, secondSeam) != 1) return 6;
        if(::write(bell[1], "!", 1) != 1) return 5;
        if(!holder.waitLog([](const auto& l) { return countContaining(l, "a reader detached (0 left)") == 1; })) return 4;
        PanelReader::Stats stats1{}, stats2{};
        {
            auto r1 = std::make_unique<PanelReader>(path, map, [&](const PanelEvent& e) { std::lock_guard g(heard1.lock); heard1.events.push_back(e); },
                                                   [&](const std::string& line) { std::lock_guard g(heard1.lock); heard1.log.push_back(line); });
            if(!heard1.waitLog([](const auto& l) { return countContaining(l, "attached to the panel holder at ") == 1; })) return 4;
            if(::write(bell[1], "!", 1) != 1) return 5;
            if(!holder.waitLog([](const auto& l) { return countContaining(l, "a reader attached (1 now)") == 2; })) return 4;
            auto r2 = std::make_unique<PanelReader>(path, map, [&](const PanelEvent& e) { std::lock_guard g(heard2.lock); heard2.events.push_back(e); },
                                                   [&](const std::string& line) { std::lock_guard g(heard2.lock); heard2.log.push_back(line); });
            if(!heard2.waitLog([](const auto& l) { return countContaining(l, "attached to the panel holder at ") == 1; })) return 4;
            if(::write(bell[1], "!", 1) != 1) return 5;
            if(!holder.waitLog([](const auto& l) { return countContaining(l, "a reader attached (2 now)") == 1; })) return 4;
            std::vector<uint8_t> burst;
            for(const auto& m : {analog(9, 500), analog(9, 501)}) burst.insert(burst.end(), m.begin(), m.end());
            if(!writeAll(data[1], burst)) return 5;
            if(::write(bell[1], "!", 1) != 1) return 5;
            if(!heard1.waitEvents(2) || !heard2.waitEvents(2)) return 4;
            stats1 = r1->stats();
            stats2 = r2->stats();
            r1.reset();
            if(::write(bell[1], "!", 1) != 1) return 5;
            if(!holder.waitLog([](const auto& l) { return countContaining(l, "a reader detached (1 left)") == 1; })) return 4;
            r2.reset();
            if(::write(bell[1], "!", 1) != 1) return 5;
            if(!holder.waitLog([](const auto& l) { return countContaining(l, "a reader detached (0 left)") == 2; })) return 4;
        }
        if(::write(bell[1], "s", 1) != 1) return 5;
        holderThread.join();
        if(holderStatus != 1) return 6;
        if(!holder.waitLog([](const auto& l) { return countContaining(l, "released ") == 1; })) return 4;
        ::close(data[0]);
        ::close(data[1]);
        ::close(bell[0]);
        ::close(bell[1]);
        ::unlink(path.c_str());
        printPrefixed("r1", heard1.events, heard1.log, stats1);
        printPrefixed("r2", heard2.events, heard2.log, stats2);
        std::printf("holder status %d\n", holderStatus);
        for(const auto& line : holder.logs()) std::printf("holder log %s\n", line.c_str());
        return 0;
    }
}

int main(int argc, char** argv)
{
    if(argc < 3) { std::fprintf(stderr, "usage: %s reader|lifecycle|holder <panel map> [socket] [device]\n", argv[0]); return 2; }
    const std::string mode = argv[1];
    if(mode == "reader") return readerMode(argv[2]);
    if(mode == "lifecycle")
    {
        if(argc < 4) { std::fprintf(stderr, "usage: %s lifecycle <panel map> <socket>\n", argv[0]); return 2; }
        return lifecycleMode(argv[2], argv[3]);
    }
    if(mode == "holder")
    {
        if(argc < 5) { std::fprintf(stderr, "usage: %s holder <panel map> <socket> <device>\n", argv[0]); return 2; }
        return holderMode(argv[2], argv[3], argv[4]);
    }
    std::fprintf(stderr, "oracle: unknown mode: %s\n", mode.c_str());
    return 2;
}
