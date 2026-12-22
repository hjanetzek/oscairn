// SPDX-License-Identifier: AGPL-3.0-or-later
//
// RFC 0021's archives: a library packed and unpacked as it was, with a plugin build (RFC 0006),
// and archives that would climb out, link, repeat, overflow, lie about their items or carry a
// file that is not the one the manifest hashed refused, leaving nothing behind.
#include "oscairn/package.h"
#include "oscairn/assets.h"
#include "oscairn/item_types.h"
#include "oscairn/library.h"
#include "oscairn/session.h"
#include "miniz/miniz.h"
#include <algorithm>
#include <cstdio>
#include <cstdlib>
#include <fstream>
#include <functional>
#include <random>
#include <string>
#include <tuple>

using namespace oscairn;
namespace fs = std::filesystem;

namespace
{
    int failures = 0;
    void check(bool ok, const std::string& what) { if(!ok) { std::fprintf(stderr, "FAIL: %s\n", what.c_str()); ++failures; } }
    void write(const fs::path& file, const std::string& text) { fs::create_directories(file.parent_path()); std::ofstream(file, std::ios::binary) << text; }
    // A manifest listing the one Sound, and `files` (each file's SHA-256 by its path).
    std::string listing(const std::string& files) { return R"({"format":"oscairn.library","version":3,"id":"abc","name":"Pack","kind":"library","items":[{"kind":"sound","id":"s1","name":"Bass","path":"Sounds/Bass.osound"}],"plugins":[],"files":{)" + files + "}}"; }
    const std::string manifest = listing("\"Sounds/Bass.osound/sound.json\":\"" + assets::sha256("{}") + "\"");

    // An archive made by hand, entry by entry; attr: the entry's Unix mode (links).
    void craft(const fs::path& archive, const std::vector<std::pair<std::string, std::string>>& entries, std::function<void(mz_zip_archive&)> extra = {})
    {
        mz_zip_archive z{};
        mz_zip_writer_init_file(&z, archive.string().c_str(), 0);
        for(const auto& [name, data] : entries) mz_zip_writer_add_mem(&z, name.c_str(), data.data(), data.size(), MZ_DEFAULT_COMPRESSION);
        if(extra) extra(z);
        mz_zip_writer_finalize_archive(&z); mz_zip_writer_end(&z);
    }
    // Sets a 32-bit field of the named entry's central directory record (offset from its signature).
    void patch(std::string& bytes, const std::string& name, size_t offset, uint32_t value)
    {
        for(size_t at = bytes.find("PK\x01\x02"); at != std::string::npos; at = bytes.find("PK\x01\x02", at + 4))
            if(bytes.compare(at + 46, name.size(), name) == 0)
            {
                for(int k = 0; k < 4; ++k) bytes[at + offset + size_t(k)] = char((value >> (8 * k)) & 0xFF);
                bytes[at + 5] = 3; // made by Unix, so the mode counts
                return;
            }
    }
    bool refused(const fs::path& archive, const fs::path& into, const std::string& what)
    {
        try { readPackage(archive, into); } catch(const std::runtime_error&) { return !fs::exists(into); }
        std::fprintf(stderr, "accepted: %s\n", what.c_str());
        return false;
    }
}

int main()
{
    std::random_device random;
    const auto root = fs::temp_directory_path() / ("oscairn-package-" + std::to_string(random()));
    fs::create_directories(root);
    try
    {
        // A library round-trips: manifest, items and their files.
        const auto staged = root / "staged";
        write(staged / "Sounds/Bass.osound/sound.json", "{}");
        write(staged / "Sounds/Bass.osound/nodes/node-1/state.bin", std::string(5000, 'x'));
        write(staged / "Assets/0123.wav", "RIFF");
        write(staged / ("Plugins/clap/synth@1/" + platform() + "/Synth.clap/Contents/binary"), "code");
        write(staged / ("Plugins/clap/synth@1/" + platform() + "/Synth.clap/.DS_Store"), "hidden");
        const auto build = "Plugins/clap/synth@1/" + platform() + "/Synth.clap";
        Package p; p.id = "abc"; p.name = "Pack"; p.items = {{"sound", "s1", "Bass", "Sounds/Bass.osound"}};
        p.plugins = {{"clap", "synth", "1", "Synth", {{platform(), build, bundleDigest(staged / build)}}}};
        writePackage(root / "Pack.olib", p, staged);
        bool again = false; try { writePackage(root / "Pack.olib", p, staged); } catch(const std::runtime_error&) { again = true; }
        check(again, "an existing archive is not overwritten");
        const auto read = readPackage(root / "Pack.olib", root / "out");
        check(read.id == "abc" && read.name == "Pack" && read.kind == "library" && read.items.size() == 1 && read.items[0].path == "Sounds/Bass.osound", "the manifest round-trips");
        check(fs::file_size(root / "out/Sounds/Bass.osound/nodes/node-1/state.bin") == 5000 && fs::exists(root / "out/Assets/0123.wav"), "its files round-trip");
        check(read.plugins.size() == 1 && read.plugins[0].builds.size() == 1 && read.plugins[0].builds[0].sha256 == bundleDigest(root / "out" / build) &&
              fs::exists(root / "out" / build / "Contents/binary") && !fs::exists(root / "out" / build / ".DS_Store"), "a plugin build round-trips, without hidden files");
        check(read.files.size() == 4 && read.files.at("Assets/0123.wav") == assets::sha256("RIFF"), "every file is listed with its SHA-256");
        // A manifest past the old 4 MiB limit, as a library of thousands of items has, is read; one
        // past maxManifestBytes is refused. Padded with JSON whitespace before its closing brace.
        auto padded = [&](size_t bytes) { auto m = manifest; m.insert(m.size() - 1, std::string(bytes - m.size(), ' ')); return m; };
        craft(root / "Big.olib", {{"library.json", padded((4u << 20) + 1)}, {"Sounds/Bass.osound/sound.json", "{}"}});
        check(readPackage(root / "Big.olib", root / "big-out").items.size() == 1, "a manifest just over 4 MiB is read");
        // More entries than the old limit of 65,536, as a library of thousands of items has.
        craft(root / "Many.olib", {{"library.json", manifest}, {"Sounds/Bass.osound/sound.json", "{}"}}, [](mz_zip_archive& z) {
            for(int i = 0; i < 70000; ++i) { const auto name = "Assets/" + std::to_string(i); mz_zip_writer_add_mem(&z, name.c_str(), "", 0, 0); } });
        check(readPackage(root / "Many.olib", {}).items.size() == 1, "an archive of 70,000 entries is read");
        // Names past 64 MiB in all, long ones well under the entry limit, are refused before they pile up.
        craft(root / "Long.olib", {{"library.json", manifest}, {"Sounds/Bass.osound/sound.json", "{}"}}, [](mz_zip_archive& z) {
            const auto folder = "Assets/" + std::string(250, 'a') + "/"; // miniz reads names up to 511 bytes
            for(int i = 0; i < 135000; ++i) { auto name = std::to_string(i); name = folder + name + std::string(242 - name.size(), 'b'); mz_zip_writer_add_mem(&z, name.c_str(), "", 0, 0); } });
        check(refused(root / "Long.olib", {}, "64 MiB of names"), "64 MiB of names is refused");
        fs::remove(root / "Long.olib");
        const auto manifestOnly = readPackage(root / "Pack.olib", {});
        check(manifestOnly.items.size() == 1 && manifestOnly.items[0].id == "s1", "the manifest alone, extracting nothing");

        // Refused, leaving nothing behind.
        int n = 0;
        auto refuse = [&](const std::string& what, const std::vector<std::pair<std::string, std::string>>& entries, std::function<void(mz_zip_archive&)> extra = {},
                          std::function<void(std::string&)> after = {}) {
            const auto archive = root / ("bad" + std::to_string(++n) + ".olib");
            craft(archive, entries, extra);
            if(after)
            {
                std::ifstream in(archive, std::ios::binary); std::string bytes((std::istreambuf_iterator<char>(in)), {}); in.close();
                after(bytes);
                std::ofstream(archive, std::ios::binary | std::ios::trunc) << bytes;
            }
            check(refused(archive, root / ("bad-out" + std::to_string(n)), what), what + " is refused");
        };
        const std::pair<std::string, std::string> sound{"Sounds/Bass.osound/sound.json", "{}"}, top{"library.json", manifest};
        refuse("a path climbing out", {top, sound, {"Sounds/../../escape.txt", "x"}});
        // miniz will not write a leading slash, so a same-length name is renamed in the bytes.
        refuse("an absolute path", {top, sound, {"Ztmp/escape.txt", "x"}}, {}, [](std::string& bytes) {
            for(auto at = bytes.find("Ztmp/escape.txt"); at != std::string::npos; at = bytes.find("Ztmp/escape.txt", at)) bytes[at] = '/'; });
        refuse("a drive", {top, sound, {"Sounds/C:evil", "x"}});
        refuse("a backslash", {top, sound, {"Sounds\\..\\evil", "x"}});
        refuse("an entry outside the folders", {top, sound, {"bin/run.sh", "x"}});
        refuse("a hidden entry", {top, sound, {"Sounds/.hidden", "x"}});
        refuse("an entry twice", {top, sound, sound});
        refuse("no manifest", {sound});
        refuse("a manifest naming a missing item", {{"library.json", manifest}});
        refuse("another format", {{"library.json", R"({"format":"other","version":1,"id":"a","name":"b","kind":"library","items":[]})"}});
        // Patched after writing: an entry marked as a link, and one declaring a huge size.
        refuse("a link", {top, sound, {"Assets/link", "/etc/passwd"}}, {}, [](std::string& bytes) { patch(bytes, "Assets/link", 38, (0120777u << 16)); });
        refuse("a manifest over the limit", {{"library.json", padded(size_t(maxManifestBytes) + 1)}, sound});
        refuse("an entry over 2 GiB", {top, sound, {"Assets/big.bin", "x"}}, {}, [](std::string& bytes) { patch(bytes, "Assets/big.bin", 24, 0xF0000000u); });
        // Files that are not what the manifest says.
        refuse("a file changed after it was hashed", {{"library.json", manifest}, {"Sounds/Bass.osound/sound.json", "{ }"}});
        refuse("a file the manifest does not list", {top, sound, {"Assets/extra.wav", "x"}});
        refuse("a file the manifest lists that is missing", {{"library.json", listing("\"Sounds/Bass.osound/sound.json\":\"" + assets::sha256("{}") + "\",\"Assets/gone.wav\":\"" + assets::sha256("x") + "\"")}, sound});
        const auto binary = "Plugins/clap/synth@1/" + platform() + "/Synth.clap/Contents/binary";
        auto withBuild = [&](const std::string& digest, const std::string& forPlatform = platform()) {
            auto m = listing("\"Sounds/Bass.osound/sound.json\":\"" + assets::sha256("{}") + "\",\"" + binary + "\":\"" + assets::sha256("code") + "\"");
            return m.replace(m.find("\"plugins\":[]"), 12, "\"plugins\":[{\"format\":\"clap\",\"id\":\"synth\",\"version\":\"1\",\"name\":\"Synth\",\"builds\":[{\"platform\":\"" + forPlatform + "\",\"path\":\"" + build + "\",\"sha256\":\"" + digest + "\"}]}]");
        };
        refuse("a plugin build whose digest is not its own", {{"library.json", withBuild(std::string(64, '0'))}, sound, {binary, "code"}});
        refuse("a plugin build that is not in the archive", {{"library.json", withBuild(bundleDigest(staged / build))}, sound});
        // A build's platform names a folder in the plugin store: one that climbs out would replace what is there.
        refuse("a plugin build for no known platform", {{"library.json", withBuild(bundleDigest(staged / build), "../../../Performances")}, sound, {binary, "code"}});
        check(!fs::exists(root / "escape.txt") && !fs::exists("/tmp/escape.txt"), "nothing escaped");
        // An archive made for one device (RFC 0031): another platform's build may be absent, with
        // the files under it; this device's may not, nor may a build that is there not match.
        {
            const std::string elsewhere = platform() == "linux-arm64" ? "macos-arm64" : "linux-arm64";
            craft(root / "Elsewhere.olib", {{"library.json", withBuild(bundleDigest(staged / build), elsewhere)}, sound});
            const auto got = readPackage(root / "Elsewhere.olib", root / "elsewhere-out");
            check(got.plugins.size() == 1 && got.plugins[0].builds.empty() && got.plugins[0].absent == std::vector<std::string>{elsewhere} && got.files.size() == 1,
                  "another platform's build left out is read, without it or its files");
            check(readPackage(root / "Elsewhere.olib", {}, "").plugins.at(0).absent.size() == 1, "and with no platform required");
            bool own = false; try { readPackage(root / "Elsewhere.olib", {}, elsewhere); } catch(const std::runtime_error& e) { own = std::string(e.what()).find("another device") != std::string::npos; }
            check(own, "a build for the platform required, left out, is refused");
            bool unsignable = false; try { signPackage(root / "Elsewhere.olib", signing::makeKey(root / "elsewhere.key")); } catch(const std::runtime_error& e) { unsignable = std::string(e.what()).find("whole release") != std::string::npos; }
            check(unsignable, "it is not signed again, which would rewrite its manifest without the builds it leaves out");
            refuse("another platform's build that is there with another digest", {{"library.json", withBuild(std::string(64, '0'), elsewhere)}, sound, {binary, "code"}});
            auto twoFiles = withBuild(bundleDigest(staged / build), elsewhere);
            twoFiles.insert(twoFiles.find("\"files\":{") + 9, "\"" + build + "/Contents/more\":\"" + assets::sha256("more") + "\",");
            refuse("another platform's build half there", {{"library.json", twoFiles}, sound, {binary, "code"}});
        }
        // The package's ID names the library's folder, and an exported item's ID is its package's:
        // either one that is not a plain folder name is refused (as JSON: a\b is "a\\b"). Windows
        // drops a trailing dot from a folder's name, so the folder would not be the ID.
        for(const std::string bad : std::vector<std::string>{"../x", ".x", "a/b", "a\\\\b", "a:b", "x.", "", "a\\\"b", std::string(65, 'a')})
        {
            refuse("the package ID \"" + bad + "\"", {{"library.json", std::string(manifest).replace(manifest.find("\"id\":\"abc\""), 10, "\"id\":\"" + bad + "\"")}, sound});
            refuse("the item ID \"" + bad + "\"", {{"library.json", std::string(manifest).replace(manifest.find("\"id\":\"s1\""), 9, "\"id\":\"" + bad + "\"")}, sound});
        }
        for(const std::string good : std::vector<std::string>{"com.example.pack", "a", "A-b_c.9", "0123456789abcdef", std::string(64, 'a')})
        {
            craft(root / "Good.olib", {{"library.json", std::string(manifest).replace(manifest.find("\"id\":\"s1\""), 9, "\"id\":\"" + good + "\"").replace(manifest.find("\"id\":\"abc\""), 10, "\"id\":\"" + good + "\"")}, sound});
            std::string why; try { readPackage(root / "Good.olib", {}); } catch(const std::exception& e) { why = e.what(); }
            check(why.empty(), "the ID " + good + " is a plain name: " + why);
            fs::remove(root / "Good.olib");
        }
        refuse("version 2",{{"library.json", std::string(manifest).replace(manifest.find("\"version\":3"), 11, "\"version\":2")}, sound});
        // A plugin's ID or version is a line of words in a build report (tools/package-repository
        // build-index.py, #505): empty, or holding any whitespace or control character, would split
        // or forge a `build` line. Each is refused here, at the manifest, as the index builder refuses it.
        {
            auto pluginManifest = [&](const std::string& id, const std::string& version) {
                auto m = withBuild(bundleDigest(staged / build));
                m.replace(m.find("\"id\":\"synth\""), 12, "\"id\":\"" + id + "\"");
                m.replace(m.find("\"version\":\"1\""), 13, "\"version\":\"" + version + "\"");
                return m;
            };
            for(const auto& [what, id, version] : std::vector<std::tuple<std::string, std::string, std::string>>{
                     {"a version with a forged build line", "synth", "2.1.0 linux-arm64 " + std::string(64, 'k') + "\\nx"},
                     {"a version with a tab", "synth", "1\\t0"},
                     {"a version with a NUL", "synth", "1\\u00000"}, // escaped: a raw NUL is not JSON, so the reader would refuse it for that
                     {"a version with a zero-width space", "synth", "1\\u200b0"},
                     {"an empty ID", "", "1"},
                     {"an ID with a space", "my synth", "1"}})
            {
                refuse(what, {{"library.json", pluginManifest(id, version)}, sound, {binary, "code"}});
            }
            // A normal plugin package still loads.
            craft(root / "Plain.olib", {{"library.json", pluginManifest("synth", "1.0")}, sound, {binary, "code"}});
            check(readPackage(root / "Plain.olib", {}).plugins.size() == 1, "a plugin package with a plain ID and version still loads");
        }
        // A plugin package: plugin builds and no items.
        {
            const auto onlyPlugin = root / "plugin-only";
            write(onlyPlugin / build / "Contents/binary", "code");
            Package plugin; plugin.id = "synth"; plugin.name = "Synth"; plugin.kind = "plugin"; plugin.license = "MIT";
            plugin.plugins = {{"clap", "synth", "1", "Synth", {{platform(), build, bundleDigest(onlyPlugin / build)}}}};
            writePackage(root / "Plugin.olib", plugin, onlyPlugin);
            const auto got = readPackage(root / "Plugin.olib", root / "plugin-out");
            check(got.kind == "plugin" && got.items.empty() && got.plugins.size() == 1 && fs::exists(root / "plugin-out" / build / "Contents/binary"), "a plugin package round-trips");
            // One bundle holding two plugins: both list it; the same plugin twice is refused.
            plugin.plugins.push_back({"clap", "synth.two", "1", "Synth Two", {{platform(), build, bundleDigest(onlyPlugin / build)}}});
            writePackage(root / "Two.olib", plugin, onlyPlugin);
            check(readPackage(root / "Two.olib", root / "two-out").plugins.size() == 2, "two plugins share one bundle");
            plugin.plugins[1].id = "synth";
            writePackage(root / "Twice.olib", plugin, onlyPlugin);
            check(refused(root / "Twice.olib", root / "twice-out", "a plugin listed twice"), "a plugin listed twice is refused");
            plugin.plugins.pop_back();
            // Its license and source: a plugin package names a license; under the GPL, LGPL or AGPL
            // it carries its source and a license text, and a source is an https:// address and a revision.
            int n = 0;
            auto packs = [&](Package q, bool withText) {
                const auto from = root / ("licensed-" + std::to_string(++n));
                fs::copy(onlyPlugin, from, fs::copy_options::recursive);
                if(withText) write(from / "Licenses/COPYING", "GPL");
                const auto file = root / ("Licensed-" + std::to_string(n) + ".olib");
                writePackage(file, q, from);
                try { const auto got = readPackage(file, root / ("licensed-out-" + std::to_string(n))); return got.license == q.license && got.sourceUrl == q.sourceUrl && got.sourceRevision == q.sourceRevision; }
                catch(const std::runtime_error&) { return false; }
            };
            auto gpl = plugin; gpl.license = "GPL-3.0-or-later";
            check(!packs([&] { auto q = plugin; q.license.clear(); return q; }(), false), "a plugin package without a license is refused");
            check(!packs(gpl, true), "a GPL plugin package without its source is refused");
            gpl.sourceUrl = "https://github.com/example/organ"; gpl.sourceRevision = "v2.1.0";
            check(!packs(gpl, false), "a GPL plugin package without a license text is refused");
            check(packs(gpl, true), "a GPL plugin package with its source and license text is read, with them");
            auto lgpl = gpl; lgpl.license = "MIT AND (LGPL-2.1-or-later OR BSD-3-Clause)"; lgpl.sourceUrl.clear();
            check(!packs(lgpl, true), "an expression naming the LGPL needs the source too");
            for(const auto& [url, revision] : std::vector<std::pair<std::string, std::string>>{{"http://example.com/x", "v1"}, {"https://example.com/x", ""}, {"https://example.com/x y", "v1"}, {"https://example.com/x", "a b"}})
            {
                auto q = gpl; q.sourceUrl = url; q.sourceRevision = revision;
                check(!packs(q, true), "the source " + url + " at \"" + revision + "\" is refused");
            }
            auto pluginKind = [&](std::string m) { return m.replace(m.find("\"kind\":\"library\""), 16, "\"kind\":\"plugin\""); };
            refuse("a plugin package with items", {{"library.json", pluginKind(withBuild(bundleDigest(staged / build)))}, sound, {binary, "code"}});
            refuse("a plugin package with no plugins", {{"library.json", R"({"format":"oscairn.library","version":3,"id":"abc","name":"Pack","kind":"plugin","items":[],"plugins":[],"files":{}})"}});
            refuse("an app package, not built yet", {{"library.json", std::string(manifest).replace(manifest.find("\"kind\":\"library\""), 16, "\"kind\":\"app\"")}, sound});
        }

        // An asset package lists each file's size (docs/library-archive.md): one that is not the entry's is refused on reading.
        {
            const auto lib = root / "assets";
            write(lib / "Assets/patches/Saw.fxp", "CcnK patch bytes"); write(lib / "Assets/basic.wt", "vawt table bytes");
            Package a; a.kind = "asset"; a.id = "org.example.assets"; a.name = "Assets"; a.license = "MIT"; a.assetVersion = "1.0";
            a.assets = {{"patches/Saw.fxp", assets::sha256("CcnK patch bytes"), 16}, {"basic.wt", assets::sha256("vawt table bytes"), 16}};
            writePackage(root / "Assets.olib", a, lib);
            check(readPackage(root / "Assets.olib", {}).assets.size() == 2, "an asset package is read");
            a.assets[1].size = 17;
            writePackage(root / "WrongSize.olib", a, lib);
            bool wrong = false; try { readPackage(root / "WrongSize.olib", {}); } catch(const std::runtime_error&) { wrong = true; }
            check(wrong, "an asset package listing a wrong size is refused on reading");
        }

        // A path of 610 bytes, under the 1024 the docs allow, is read and extracted.
        {
            const std::string longName = "Assets/" + std::string(250, 'a') + "/" + std::string(250, 'b') + "/" + std::string(100, 'c');
            craft(root / "LongPath.olib", {{"library.json", listing("\"Sounds/Bass.osound/sound.json\":\"" + assets::sha256("{}") + "\",\"" + longName + "\":\"" + assets::sha256("x") + "\"")}, sound, {longName, "x"}});
            std::string why; try { readPackage(root / "LongPath.olib", root / "long-path-out"); } catch(const std::exception& e) { why = e.what(); }
            check(why.empty(), "a 610-byte path is extracted: " + why);
        }

        // An item's document is a file: a folder entry of its name is not it.
        {
            craft(root / "FolderDocument.olib", {{"library.json", listing("")}}, [](mz_zip_archive& z) { mz_zip_writer_add_mem(&z, "Sounds/Bass.osound/sound.json/", "", 0, 0); });
            bool folder = false; try { readPackage(root / "FolderDocument.olib", {}); } catch(const std::runtime_error&) { folder = true; }
            check(folder, "an item whose document is a folder entry is refused on reading");
        }

        // A name that is a file and also a folder holding others cannot be unpacked: refused on reading.
        {
            craft(root / "FileAndFolder.olib", {top, sound, {"Assets/x", "x"}, {"Assets/x/y", "y"}});
            bool both = false; try { readPackage(root / "FileAndFolder.olib", {}); } catch(const std::runtime_error&) { both = true; }
            check(both, "an entry that is both a file and a folder is refused on reading");
        }

        // Names that differ only in case unpack as one file on some filesystems: refused on reading, on every platform.
        {
            craft(root / "CaseOnly.olib", {top, sound, {"Assets/A", "x"}, {"Assets/a", "y"}});
            bool same = false; try { readPackage(root / "CaseOnly.olib", {}); } catch(const std::runtime_error&) { same = true; }
            check(same, "names differing only in case are refused on reading");
        }

        // Signatures (RFC 0006): an item, a build and the whole archive, each verified on reading.
        const auto mine = signing::makeKey(root / "mine.key"), other = signing::makeKey(root / "other.key");
        const auto signedRoot = root / "signed";
        const auto doc = signedRoot / "Sounds/Bass.osound/sound.json";
        write(doc, R"({"format":"oscairn.sound","info":{"id":"s1","name":"Bass"},"nodes":[]})");
        write(signedRoot / "Sounds/Bass.osound/nodes/node-1/state.bin", "state");
        write(signedRoot / binary, "code");
        auto itemSig = [&](const signing::Key& k) { return signing::Signature{k.publicKey, signing::sign(k, signing::itemMessage(contentHash(doc)))}; };
        auto buildSig = [&](const signing::Key& k) { return signing::Signature{k.publicKey, signing::sign(k, signing::buildMessage("clap", "synth", "1", platform(), bundleDigest(signedRoot / build)))}; };
        Package s; s.id = "abc"; s.name = "Pack";
        s.items = {{"sound", "s1", "Bass", "Sounds/Bass.osound", {itemSig(mine)}}};
        s.plugins = {{"clap", "synth", "1", "Synth", {{platform(), build, bundleDigest(signedRoot / build), {buildSig(mine)}}}}};
        writePackage(root / "Signed.olib", s, signedRoot, &mine);
        const auto got = readPackage(root / "Signed.olib", root / "signed-out");
        check(got.signature.key == mine.publicKey && got.items.at(0).signatures.size() == 1 && got.items[0].signatures[0].key == mine.publicKey &&
              got.plugins.at(0).builds.at(0).signatures.size() == 1 && got.plugins[0].builds[0].signatures[0].key == mine.publicKey, "item, build and archive signatures verify, and say who signed");
        check(readPackage(root / "Signed.olib", {}).signature.key == mine.publicKey, "the archive's signature is checked from the manifest alone");
        // The whole archive signed afterwards, as oscairn-sign does.
        writePackage(root / "Later.olib", p, staged);
        signPackage(root / "Later.olib", other);
        check(readPackage(root / "Later.olib", {}).signature.key == other.publicKey, "an archive signed afterwards verifies");

        // Each refused: entries of the signed archive rewritten as one who changed it would.
        auto entries = [](const fs::path& archive) {
            std::vector<std::pair<std::string, std::string>> out;
            mz_zip_archive z{}; mz_zip_reader_init_file(&z, archive.string().c_str(), 0);
            for(mz_uint i = 0; i < mz_zip_reader_get_num_files(&z); ++i)
            {
                mz_zip_archive_file_stat st; mz_zip_reader_file_stat(&z, i, &st);
                if(mz_zip_reader_is_file_a_directory(&z, i)) continue;
                std::string data(size_t(st.m_uncomp_size), '\0'); mz_zip_reader_extract_to_mem(&z, i, data.data(), data.size(), 0);
                out.push_back({st.m_filename, data});
            }
            mz_zip_reader_end(&z);
            return out;
        };
        auto edited = [&](const std::string& entry, const std::function<void(std::string&)>& change) {
            auto all = entries(root / "Signed.olib");
            for(auto& [name, data] : all) if(name == entry) change(data);
            return all;
        };
        refuse("a manifest changed under the archive's signature", edited("library.json", [](std::string& m) { m.replace(m.find("\"Pack\""), 6, "\"Pick\""); }));
        refuse("an archive signature by another key", edited("library.sig", [&](std::string& sig) { sig.replace(sig.find(mine.publicKey), 64, other.publicKey); }));
        // An item or build changed, and the manifest's hashes made to match, without the archive's signature.
        Package unsignedWhole = s;
        write(signedRoot / "Sounds/Bass.osound/nodes/node-1/state.bin", "tampered");
        writePackage(root / "TamperedItem.olib", unsignedWhole, signedRoot);
        check(refused(root / "TamperedItem.olib", root / "tampered-item", "a tampered item"), "a tampered item is refused by its signature");
        write(signedRoot / "Sounds/Bass.osound/nodes/node-1/state.bin", "state");
        write(signedRoot / binary, "evil");
        unsignedWhole.plugins[0].builds[0].sha256 = bundleDigest(signedRoot / build);
        writePackage(root / "TamperedBuild.olib", unsignedWhole, signedRoot);
        check(refused(root / "TamperedBuild.olib", {}, "a tampered build") && refused(root / "TamperedBuild.olib", root / "tampered-build", "a tampered build"), "a tampered build is refused by its signature");
        write(signedRoot / binary, "code");
        Package forged = s;
        forged.items[0].signatures[0].key = other.publicKey;
        writePackage(root / "OtherItemKey.olib", forged, signedRoot);
        check(refused(root / "OtherItemKey.olib", root / "other-item", "an item signature by another key"), "an item signature by another key is refused");
        forged = s; forged.plugins[0].builds[0].signatures[0].key = other.publicKey;
        writePackage(root / "OtherBuildKey.olib", forged, signedRoot);
        check(refused(root / "OtherBuildKey.olib", {}, "a build signature by another key"), "a build signature by another key is refused");

        // Display names (package, item, plugin): reject control, bidi, invisible/format, non-space whitespace and >128 chars.
        {
            const std::vector<std::pair<const char*, std::string>> badNames{
                {"newline", "Lib\nFake"},
                {"bidi RLO", "Lib\xE2\x80\xAE" "Fake"},
                {"ZWSP", "Lib\xE2\x80\x8B" "Fake"},
                {"tag char", "Lib\xF3\xA0\x81\x81" "Fake"},
                {"variation selector", "Lib\xEF\xB8\x8F" "Fake"},
                {"CGJ", "Lib\xCD\x8F" "Fake"},
                {"Hangul filler", "Lib\xE3\x85\xA4" "Fake"},
                {"NBSP", "Lib\xC2\xA0" "Fake"},
                {"too long", std::string(129, 'a')},
            };
            int n = 0;
            for(const auto& [label, badName] : badNames)
            {
                Package badPkg = s; badPkg.name = badName;
                const auto pathPkg = root / ("BadPkgName-" + std::to_string(++n) + ".olib");
                writePackage(pathPkg, badPkg, signedRoot);
                check(refused(pathPkg, {}, std::string("package name ") + label), std::string("package name ") + label + " is refused");

                Package badItem = s; badItem.items[0].name = badName;
                const auto pathItem = root / ("BadItemName-" + std::to_string(++n) + ".olib");
                writePackage(pathItem, badItem, signedRoot);
                check(refused(pathItem, {}, std::string("item name ") + label), std::string("item name ") + label + " is refused");

                Package badPlugin = s; badPlugin.plugins[0].name = badName;
                const auto pathPlugin = root / ("BadPluginName-" + std::to_string(++n) + ".olib");
                writePackage(pathPlugin, badPlugin, signedRoot);
                check(refused(pathPlugin, {}, std::string("plugin name ") + label), std::string("plugin name ") + label + " is refused");
            }
        }

        // Items/<type-id>/ in a version 3 archive (#775): an item, and content a handler keeps, each in its type's two-segment folder.
        {
            const std::string model = R"({"format":"oscairn.type","version":1,"id":"org.test.pack.model","name":"Model","plural":"Models","recognize":{"folder":".omodel","document":"model.json","format":"org.test.pack.model"},"storage":"managed","folder":"Items/org.test.pack.model","identity":"id"})";
            const std::string sample = R"({"format":"oscairn.type","version":1,"id":"org.test.pack.sample","name":"Sample","plural":"Samples","recognize":{"extensions":[".osp"]},"storage":"content","folder":"Items/org.test.pack.sample","identity":"content","handler":"sample"})";
            using Entries = std::vector<std::pair<std::string, std::string>>;
            auto pack = [&](const std::string& path, const Entries& more) {
                Entries entries{{"Types/org.test.pack/model.json", model}, {"Types/org.test.pack/sample.json", sample}, {"Items/org.test.pack.model/One.omodel/model.json", "{}"}};
                entries.insert(entries.end(), more.begin(), more.end());
                std::string files;
                for(const auto& [name, data] : entries) files += (files.empty() ? "\"" : ",\"") + name + "\":\"" + assets::sha256(data) + "\"";
                entries.insert(entries.begin(), {"library.json", R"({"format":"oscairn.library","version":3,"id":"org.test.pack","name":"Pack","kind":"library","items":[{"kind":"org.test.pack.model","id":"m1","name":"One","path":")" + path + R"("}],"plugins":[],"files":{)" + files + "}}"});
                return entries;
            };
            const std::string one = "Items/org.test.pack.model/One.omodel", kept = "Items/org.test.pack.sample/" + std::string(64, 'a') + ".osp";
            craft(root / "Items.olib", pack(one, {{kept, "x"}}));
            const auto held = readPackage(root / "Items.olib", root / "items-out");
            check(held.items.size() == 1 && held.items[0].path == one && held.contents == std::vector<std::string>{kept} && fs::exists(root / "items-out" / one / "model.json"),
                  "items and kept content in Items/<type-id>/ are read");
            refuse("kept content in Items/<type-id>/ not named by its ID", pack(one, {{"Items/org.test.pack.sample/kick.osp", "x"}}));
            refuse("a folder in Items/ of no known type", pack(one, {{"Items/org.test.pack.other/a.txt", "x"}}));
            refuse("an item's path that is its type's folder alone", pack("Items/org.test.pack.model", {}));
        }

        // RFC 0052 (#785): model packages, soft modelsFor relation, dormant items, hostile limits, and all install orders.
        {
            const std::string zeroHash(64, '0');
            const std::string voicingType = R"({"format":"oscairn.type","version":1,"id":"org.oscairn.organ.voicing","name":"Voicing","plural":"Voicings","recognize":{"folder":".ovoicing","document":"voicing.json","format":"org.oscairn.organ.voicing"},"storage":"managed","folder":"Items/org.oscairn.organ.voicing","identity":"id"})";
            const std::string b3Doc = R"({"format":"org.oscairn.organ.voicing","version":1,"info":{"id":"b3-1958","name":"1958 B3","description":"Classic","tags":["vintage"],"color":"","revision":"r1","parent":"","hash":"","origin":null},"drawbars":"888000000"})";

            // Plugin package declaring the voicing type (library part with Types/ only, no items).
            const auto pluginSrc = root / "organ-plugin-src";
            write(pluginSrc / "Types/org.oscairn.organ/voicing.json", voicingType);
            const std::string pluginManifest = R"({"format":"oscairn.package","version":4,"id":"org.oscairn.organ","name":"Organ","release":"1.2.0","license":"MIT","dependencies":{"packages":[]},"plugins":[],"parts":[{"kind":"library","role":"required","id":"org.oscairn.organ","version":"1.2.0","name":"Organ","listing":{"sha256":")" + zeroHash + R"(","size":1},"installed":1,"items":[]}]})";
            const auto pluginOlib = root / "organ.olib";
            writePackage4(pluginOlib, pluginManifest, {pluginSrc});

            // Model package carrying a voicing item, with soft modelsFor (not dependencies.packages).
            const auto modelSrc = root / "hammond-src";
            write(modelSrc / "Items/org.oscairn.organ.voicing/1958 B3.ovoicing/voicing.json", b3Doc);
            const std::string modelManifest = R"({"format":"oscairn.package","version":4,"id":"org.oscairn.organ.hammond","name":"Hammond Models","release":"1.0.0","license":"CC0-1.0","dependencies":{"packages":[]},"modelsFor":{"id":"org.oscairn.organ","version":"1.2.0"},"plugins":[],"parts":[{"kind":"library","role":"required","id":"org.oscairn.organ.hammond","version":"1.0.0","name":"Hammond Models","listing":{"sha256":")" + zeroHash + R"(","size":1},"installed":1,"items":[{"kind":"org.oscairn.organ.voicing","id":"b3-1958","name":"1958 B3","path":"Items/org.oscairn.organ.voicing/1958 B3.ovoicing","signatures":[]}]}]})";
            const auto modelOlib = root / "hammond.olib";
            writePackage4(modelOlib, modelManifest, {modelSrc});

            const auto opened = openPackage4(modelOlib);
            check(opened && opened->modelsFor && opened->modelsFor->id == "org.oscairn.organ" && opened->modelsFor->version == "1.2.0",
                  "openPackage4 reads modelsFor ID and optional least version");

            auto setHome = [](const fs::path& h) { fs::create_directories(h); ::setenv("OSCAIRN_DATA_HOME", h.c_str(), 1); };
            auto clearType = [] { removeItemType("org.oscairn.organ.voicing"); };

            // Order 1 & 3 & 4: Model package alone (with cached trusted repo having the plugin) -> dormant -> plugin arrives -> active -> plugin removed -> dormant again.
            {
                clearType();
                const auto h = root / "home-model-first";
                setHome(h);
                // Seed a cached index for the official repository containing org.oscairn.organ 1.2.0.
                const std::string officialKey = "6a7eceba0a34104fea44e99e8c904fc53f410b4ad7ee615bbb51bf6876630841";
                write(h / "Repositories" / officialKey / "official.index.json",
                      R"({"format":"oscairn.repository-index","version":2,"repository":"official","serial":1,"packages":[{"id":"org.oscairn.organ","name":"Organ","versions":[{"version":"1.2.0","channel":"stable"}]}]})");
                Session s(48000, 64);

                // Approval (library.contents) warns and links to the trusted repository.
                const auto contents = s.archiveContents(modelOlib.string());
                check(contents.modelsFor && !contents.modelsFor->installed &&
                      contents.modelsFor->warning.find("org.oscairn.organ 1.2.0") != std::string::npos &&
                      contents.modelsFor->repository == "https://packages.oscairn.org" &&
                      contents.modelsFor->repositoryName == "Oscairn",
                      "archiveContents warns and links to trusted repository when modelsFor plugin is not installed");

                // Install model package alone: succeeds without fetching plugin, emits warning note, item is dormant & read-only.
                const auto inst = s.installArchive(modelOlib.string(), true);
                check(inst.added == 1 && inst.modelsFor && !inst.modelsFor->installed &&
                      !inst.notes.empty() && inst.notes[0].find("org.oscairn.organ") != std::string::npos,
                      "model package installs alone with modelsFor warning note");
                Control::LibraryQuery allQ;
                const auto listed = s.libraryQuery(allQ).items;
                const auto it = std::find_if(listed.begin(), listed.end(), [](const Control::LibraryItem& x) { return x.id == "b3-1958"; });
                check(it != listed.end() && it->readOnly && it->library == "org.oscairn.organ.hammond" && it->kind == "org.oscairn.organ.voicing",
                      "dormant item is listed read-only before plugin arrives");
                bool unknownType = false;
                try { (void)s.assetItems("org.oscairn.organ.voicing", 0); } catch(const std::invalid_argument&) { unknownType = true; }
                check(unknownType, "dormant item is absent from pickers (unknown type)");

                // Install plugin package later: dormant item activates with NO reinstall!
                s.installArchive(pluginOlib.string(), true);
                const auto afterPlugin = s.libraryQuery(allQ).items;
                const auto active = std::find_if(afterPlugin.begin(), afterPlugin.end(), [](const Control::LibraryItem& x) { return x.id == "b3-1958"; });
                check(active != afterPlugin.end() && !active->readOnly, "dormant item activates (not read-only) when declaring package arrives");
                const auto picked = s.assetItems("org.oscairn.organ.voicing", 0);
                check(picked.items.size() == 1 && picked.items[0].id == "b3-1958", "activated item appears in assets.items picker with no reinstall");

                // Remove plugin package after both: item becomes read-only again (RFC 0052:179: read-only items stay listed).
                s.uninstallPackage("org.oscairn.organ", {}, {}, false, false);
                const auto afterRemove = s.libraryQuery(allQ).items;
                const auto dormantAgain = std::find_if(afterRemove.begin(), afterRemove.end(), [](const Control::LibraryItem& x) { return x.id == "b3-1958"; });
                check(dormantAgain != afterRemove.end() && dormantAgain->readOnly, "removing declaring package makes model item dormant/read-only again");
                const auto typesAfter = s.libraryTypes();
                const auto orphanedType = std::find_if(typesAfter.begin(), typesAfter.end(), [](const Control::LibraryType& t) { return t.id == "org.oscairn.organ.voicing"; });
                check(orphanedType != typesAfter.end() && orphanedType->readOnly, "removing declaring package marks type read-only");
            }

            // Order 2: Plugin package FIRST, then model package -> no warning, active immediately.
            {
                clearType();
                const auto h = root / "home-plugin-first";
                setHome(h);
                Session s(48000, 64);
                s.installArchive(pluginOlib.string(), true);
                const auto contents = s.archiveContents(modelOlib.string());
                check(contents.modelsFor && contents.modelsFor->installed && contents.modelsFor->warning.empty(),
                      "archiveContents shows no warning when modelsFor plugin is already installed");
                const auto inst = s.installArchive(modelOlib.string(), true);
                check(inst.added == 1 && inst.notes.empty() && inst.modelsFor && inst.modelsFor->installed,
                      "model package installs cleanly with no warning when plugin is already installed");
                const auto picked = s.assetItems("org.oscairn.organ.voicing", 0);
                check(picked.items.size() == 1 && picked.items[0].id == "b3-1958" && !picked.items[0].readOnly,
                      "plugin-first order activates model items immediately");
            }

            // RFC 0052 slice 8: deleting a model names both saved document kinds that use its step 1 pick.
            {
                clearType();
                const auto h = root / "home-delete-warning";
                setHome(h);
                Session s(48000, 64);
                s.installArchive(pluginOlib.string(), true);
                s.installArchive(modelOlib.string(), true);
                const auto models = s.assetItems("org.oscairn.organ.voicing", 0).items;
                check(models.size() == 1, "the deletion fixture has one installed model");
                if(models.size() == 1)
                {
                    const auto hash = models[0].hash;
                    auto saved = [&](const fs::path& folder, const std::string& file, const std::string& format, const std::string& version, const std::string& id, const std::string& name, const std::string& dependency) {
                        write(folder / file,
                              "{\"format\":\"" + format + "\",\"version\":" + version +
                              ",\"info\":{\"id\":\"" + id + "\",\"name\":\"" + name + "\",\"description\":\"\",\"tags\":[],\"color\":\"\",\"revision\":\"r\",\"parent\":\"\",\"hash\":\"\",\"origin\":null},"
                              "\"dependencies\":{\"items\":[{\"type\":\"org.oscairn.organ.voicing\",\"id\":\"" + dependency + "\",\"sha256\":\"" + hash + "\"}]},"
                              "\"nodes\":[{\"key\":\"node-1\",\"name\":\"organ\",\"plugin\":{\"format\":\"clap\",\"id\":\"org.test.organ\",\"version\":\"1.0.0\",\"pathHint\":\"\"},\"inputs\":[],\"outputs\":[],\"noteInputs\":1,\"noteOutputs\":0,\"sound\":null,\"assets\":[{\"library\":\"\",\"path\":\"org.oscairn.organ.voicing:" + dependency + "\",\"sha256\":\"" + hash + "\",\"optional\":true}]}],"
                              "\"parts\":[],\"lock\":{\"plugins\":[]}}");
                    };
                    saved(h / "Performances/Saved.oscairn", "performance.json", "oscairn.performance", "14", "aaaaaaaaaaaaaaaa", "Saved Performance", "other-id"); // step 2: same hash, another ID
                    saved(h / "Sounds/Saved.osound", "sound.json", "oscairn.sound", "9", "bbbbbbbbbbbbbbbb", "Saved Sound", "b3-1958"); // step 1: exact ID and hash
                    s.libraryRescan();
                    const auto warnings = s.deleteLibraryItem(models[0].id);
                    check(warnings.size() == 2 &&
                          std::any_of(warnings.begin(), warnings.end(), [](const auto& w) { return w.kind == "performance" && w.id == "aaaaaaaaaaaaaaaa" && w.name == "Saved Performance"; }) &&
                          std::any_of(warnings.begin(), warnings.end(), [](const auto& w) { return w.kind == "sound" && w.id == "bbbbbbbbbbbbbbbb" && w.name == "Saved Sound"; }),
                          "library.delete names the saved Performance and Sound using the removed model");
                }
            }

            // RFC 0052 slice 8: a package preview and an optional part removal name the same saved users.
            {
                clearType();
                auto optionalManifest = modelManifest;
                const auto role = optionalManifest.find("\"role\":\"required\"");
                optionalManifest.replace(role, std::string("\"role\":\"required\"").size(), "\"role\":\"optional\"");
                const auto optionalOlib = root / "hammond-optional.olib";
                writePackage4(optionalOlib, optionalManifest, {modelSrc});
                const auto h = root / "home-package-warning";
                setHome(h);
                Session s(48000, 64);
                s.installArchive(pluginOlib.string(), true);
                s.installArchive(optionalOlib.string(), true);
                const auto models = s.assetItems("org.oscairn.organ.voicing", 0).items;
                check(models.size() == 1, "the package warning fixture has one installed model");
                if(models.size() == 1)
                {
                    const auto hash = models[0].hash;
                    auto saved = [&](const fs::path& folder, const std::string& file, const std::string& format, const std::string& version, const std::string& id, const std::string& name) {
                        write(folder / file,
                              "{\"format\":\"" + format + "\",\"version\":" + version +
                              ",\"info\":{\"id\":\"" + id + "\",\"name\":\"" + name + "\",\"description\":\"\",\"tags\":[],\"color\":\"\",\"revision\":\"r\",\"parent\":\"\",\"hash\":\"\",\"origin\":null},"
                              "\"dependencies\":{\"items\":[{\"type\":\"org.oscairn.organ.voicing\",\"id\":\"b3-1958\",\"sha256\":\"" + hash + "\"}]},"
                              "\"nodes\":[{\"key\":\"node-1\",\"name\":\"organ\",\"plugin\":{\"format\":\"clap\",\"id\":\"org.test.organ\",\"version\":\"1.0.0\",\"pathHint\":\"\"},\"inputs\":[],\"outputs\":[],\"noteInputs\":1,\"noteOutputs\":0,\"sound\":null,\"assets\":[{\"library\":\"\",\"path\":\"org.oscairn.organ.voicing:b3-1958\",\"sha256\":\"" + hash + "\",\"optional\":true}]}],"
                              "\"parts\":[],\"lock\":{\"plugins\":[]}}");
                    };
                    saved(h / "Performances/Saved.oscairn", "performance.json", "oscairn.performance", "14", "aaaaaaaaaaaaaaaa", "Saved Performance");
                    saved(h / "Sounds/Saved.osound", "sound.json", "oscairn.sound", "9", "bbbbbbbbbbbbbbbb", "Saved Sound");
                    s.libraryRescan();
                    const auto preview = s.packageRemoval("org.oscairn.organ.hammond", {});
                    check(preview.warnings.size() == 2, "packages.removal names both saved users of the package's model");
                    const auto warnings = s.removePackagePart("org.oscairn.organ.hammond", "org.oscairn.organ.hammond");
                    check(warnings.size() == 2 &&
                          std::any_of(warnings.begin(), warnings.end(), [](const auto& w) { return w.kind == "performance" && w.name == "Saved Performance"; }) &&
                          std::any_of(warnings.begin(), warnings.end(), [](const auto& w) { return w.kind == "sound" && w.name == "Saved Sound"; }),
                          "packages.removePart names both saved users of the optional part's model");
                }
            }

            // RFC 0052's load rule picks the first exact copy: another remaining copy means no warning.
            {
                clearType();
                auto optionalManifest = modelManifest;
                const auto role = optionalManifest.find("\"role\":\"required\"");
                optionalManifest.replace(role, std::string("\"role\":\"required\"").size(), "\"role\":\"optional\"");
                const auto optionalOlib = root / "hammond-optional-copy.olib";
                writePackage4(optionalOlib, optionalManifest, {modelSrc});
                const auto h = root / "home-copy-warning";
                setHome(h);
                Session s(48000, 64);
                s.installArchive(pluginOlib.string(), true);
                s.installArchive(optionalOlib.string(), true);
                auto otherDoc = b3Doc;
                otherDoc.replace(otherDoc.find("1958 B3"), 7, "0 first");
                write(h / "Libraries/other-models/library.json",
                      R"({"format":"oscairn.library","version":1,"id":"other-models","name":"Other","items":[{"kind":"org.oscairn.organ.voicing","id":"b3-1958","name":"0 first","path":"Items/org.oscairn.organ.voicing/0 first.ovoicing","signatures":[]}]})");
                write(h / "Libraries/other-models/Items/org.oscairn.organ.voicing/0 first.ovoicing/voicing.json", otherDoc);
                s.libraryRescan();
                const auto models = s.assetItems("org.oscairn.organ.voicing", 0).items;
                check(models.size() == 2 && models[0].name == "0 first" && models[0].hash == models[1].hash,
                      "the other exact copy sorts first and has the same managed hash");
                if(models.size() == 2)
                {
                    const auto hash = models[0].hash;
                    write(h / "Performances/Saved.oscairn/performance.json",
                          "{\"format\":\"oscairn.performance\",\"version\":14,\"info\":{\"id\":\"aaaaaaaaaaaaaaaa\",\"name\":\"Saved Performance\",\"description\":\"\",\"tags\":[],\"color\":\"\",\"revision\":\"r\",\"parent\":\"\",\"hash\":\"\",\"origin\":null},"
                          "\"dependencies\":{\"items\":[{\"type\":\"org.oscairn.organ.voicing\",\"id\":\"b3-1958\",\"sha256\":\"" + hash + "\"}]},"
                          "\"nodes\":[{\"key\":\"node-1\",\"name\":\"organ\",\"plugin\":{\"format\":\"clap\",\"id\":\"org.test.organ\",\"version\":\"1.0.0\",\"pathHint\":\"\"},\"inputs\":[],\"outputs\":[],\"noteInputs\":1,\"noteOutputs\":0,\"sound\":null,\"assets\":[{\"library\":\"\",\"path\":\"org.oscairn.organ.voicing:b3-1958\",\"sha256\":\"" + hash + "\",\"optional\":true}]}],\"parts\":[],\"lock\":{\"plugins\":[]}}");
                    s.libraryRescan();
                    const auto preview = s.packageRemoval("org.oscairn.organ.hammond", {});
                    check(preview.warnings.empty(), "packages.removal does not warn when another exact copy is picked");
                    const auto warnings = s.removePackagePart("org.oscairn.organ.hammond", "org.oscairn.organ.hammond");
                    check(warnings.empty(), "packages.removePart does not warn when another exact copy remains");
                    check(fs::exists(h / "Libraries/other-models/Items/org.oscairn.organ.voicing/0 first.ovoicing/voicing.json"), "the satisfying copy stays installed");
                }
            }

            // Hostile dormant inputs: each limit / rule refuses cleanly with nothing installed.
            {
                clearType();
                const auto h = root / "home-hostile";
                setHome(h);
                Session s(48000, 64);
                auto mustRefuse = [&](const fs::path& olib, const std::string& label) {
                    bool ok = false;
                    try { s.installArchive(olib.string(), true); } catch(const std::exception&) { ok = true; }
                    check(ok, "hostile dormant package refused: " + label);
                };

                // 1. Unparseable dormant document.
                {
                    const auto src = root / "bad-json-src";
                    write(src / "Items/org.oscairn.organ.voicing/Bad.ovoicing/voicing.json", "{not valid json");
                    const auto olib = root / "bad-json.olib";
                    const std::string m = R"({"format":"oscairn.package","version":4,"id":"org.example.bad1","name":"Bad","release":"1.0.0","license":"MIT","dependencies":{"packages":[]},"plugins":[],"parts":[{"kind":"library","role":"required","id":"org.example.bad1","version":"1.0.0","name":"Bad","listing":{"sha256":")" + zeroHash + R"(","size":1},"installed":1,"items":[{"kind":"org.oscairn.organ.voicing","id":"b1","name":"Bad","path":"Items/org.oscairn.organ.voicing/Bad.ovoicing","signatures":[]}]}]})";
                    writePackage4(olib, m, {src});
                    mustRefuse(olib, "unparseable dormant document");
                }
                // 2. Stray file in unknown folder outside any declared item.
                {
                    const auto src = root / "stray-src";
                    write(src / "Items/org.oscairn.organ.voicing/1958 B3.ovoicing/voicing.json", b3Doc);
                    write(src / "Items/org.oscairn.organ.voicing/stray.txt", "stray");
                    const auto olib = root / "stray.olib";
                    const std::string m = R"({"format":"oscairn.package","version":4,"id":"org.example.bad2","name":"Bad2","release":"1.0.0","license":"MIT","dependencies":{"packages":[]},"plugins":[],"parts":[{"kind":"library","role":"required","id":"org.example.bad2","version":"1.0.0","name":"Bad2","listing":{"sha256":")" + zeroHash + R"(","size":1},"installed":1,"items":[{"kind":"org.oscairn.organ.voicing","id":"b3-1958","name":"1958 B3","path":"Items/org.oscairn.organ.voicing/1958 B3.ovoicing","signatures":[]}]}]})";
                    writePackage4(olib, m, {src});
                    mustRefuse(olib, "stray file outside dormant item folder");
                }
                // 3. Dormant path depth exceeded (> 8 components).
                {
                    const auto src = root / "deep-src";
                    write(src / "Items/org.oscairn.organ.voicing/1958 B3.ovoicing/voicing.json", b3Doc);
                    write(src / "Items/org.oscairn.organ.voicing/1958 B3.ovoicing/a/b/c/d/e/f/too-deep.bin", "x");
                    const auto olib = root / "deep.olib";
                    const std::string m = R"({"format":"oscairn.package","version":4,"id":"org.example.bad3","name":"Bad3","release":"1.0.0","license":"MIT","dependencies":{"packages":[]},"plugins":[],"parts":[{"kind":"library","role":"required","id":"org.example.bad3","version":"1.0.0","name":"Bad3","listing":{"sha256":")" + zeroHash + R"(","size":1},"installed":1,"items":[{"kind":"org.oscairn.organ.voicing","id":"b3-1958","name":"1958 B3","path":"Items/org.oscairn.organ.voicing/1958 B3.ovoicing","signatures":[]}]}]})";
                    writePackage4(olib, m, {src});
                    mustRefuse(olib, "dormant path depth exceeded");
                }
                // 4. Reserved Windows device name in dormant item path.
                {
                    const auto src = root / "reserved-src";
                    write(src / "Items/org.oscairn.organ.voicing/1958 B3.ovoicing/voicing.json", b3Doc);
                    write(src / "Items/org.oscairn.organ.voicing/1958 B3.ovoicing/NUL.txt", "x");
                    const auto olib = root / "reserved.olib";
                    const std::string m = R"({"format":"oscairn.package","version":4,"id":"org.example.bad4","name":"Bad4","release":"1.0.0","license":"MIT","dependencies":{"packages":[]},"plugins":[],"parts":[{"kind":"library","role":"required","id":"org.example.bad4","version":"1.0.0","name":"Bad4","listing":{"sha256":")" + zeroHash + R"(","size":1},"installed":1,"items":[{"kind":"org.oscairn.organ.voicing","id":"b3-1958","name":"1958 B3","path":"Items/org.oscairn.organ.voicing/1958 B3.ovoicing","signatures":[]}]}]})";
                    writePackage4(olib, m, {src});
                    mustRefuse(olib, "reserved component name in dormant item");
                }
            }
            clearType();
        }
    }
    catch(const std::exception& e) { std::fprintf(stderr, "FAIL: %s\n", e.what()); ++failures; }
    fs::remove_all(root);
    if(!failures) std::puts("ok: archives round-trip, and unsafe ones are refused");
    return failures ? 1 : 0;
}
