// SPDX-License-Identifier: AGPL-3.0-or-later
#pragma once
#include "oscairn/control.h"
#include "oscairn/item_types.h"
#include <filesystem>
#include <map>
#include <memory>
#include <mutex>
#include <set>
#include <string>
#include <vector>

namespace oscairn
{
    struct ItemListing;
    /// The library (RFC 0021): the items of every type it indexes (RFC 0023: Performances, Sounds
    /// and the rest) in the user's library folders, found by scanning,
    /// with their info blocks (name, tags, description) read from each file. Files first: the
    /// index under library/ is a cache of what was read, kept by each file's time so a rescan
    /// reads only what changed, and deleting it loses nothing. Favorites and recently used are
    /// the user's own, in library/user.json, never in the items' files. Control thread.
    /// The index is SQLite's (library/index.sqlite, RFC 0023 step 5), written only where a
    /// rescan found a change; one damaged or of another version is built again.
    class Library
    {
    public:
        // dataHome: OSCAIRN_DATA_HOME's folder (empty: that, else the platform's); the library
        // folders are its types' folders (Performances/, Sounds/...), the cache and user file its library/.
        explicit Library(std::filesystem::path dataHome = {});
        ~Library(); // stops its extractors, ending a run under way
        std::filesystem::path performances() const { return home_ / "Performances"; }
        // Installed libraries (RFC 0021): each in its own folder here, named by its ID, with its
        // manifest (library.json) and its items' folders. Their items are locked.
        const std::filesystem::path& libraries() const { return libraries_; }
        std::vector<Control::InstalledLibrary> installed() const;
        // Whether an installed library is the owner itself or one of its dotted library parts.
        bool installedOwns(const ItemType& t) const;
        uint32_t rescan();
        // Takes in what extractors (RFC 0023 step 4) answered since the last rescan, rescanning
        // when there is something: in-place files of a type with an extractor are read off this
        // thread, by the scan helper (placementPolicy().scan; with none, by name and path only),
        // and listed once it answers.
        void collect();
        Control::LibraryResult query(const Control::LibraryQuery&) const;
        const Control::LibraryItem* find(const std::string& id) const;
        const std::vector<Control::LibraryItem>& items() const { return items_; }
        // Every indexed item, including copies that library.query lists once by ID (RFC 0052).
        const std::vector<Control::LibraryItem>& allItems() const { return allItems_; }
        void setFavorite(const std::string& id, bool favorite);
        void used(const std::string& id); // most recent first; at most 50 kept
        void setTag(const std::string& tag, bool hidden, const std::string& color);
        // A folder for a new item of a type the library indexes (its kind or ID, RFC 0023) named
        // `name`, its name made safe and unique.
        std::filesystem::path newFolder(const std::string& name, const std::string& kind) const;
        // A type a package declares (RFC 0023 step 3), kept as Types/<package ID>/<type ID>.json in
        // the data folder and known from now on. Its items are read-only while that package is not
        // installed here as a library; with none left, the type is forgotten at a rescan.
        void installType(const ItemType& type, const std::string& manifest);
        // Forgets each type whose package is not installed and that has no items left: at the
        // start, and after an item is deleted or a library uninstalled.
        void forgetOrphans();
        // Folders indexed in place (step 3), the user's choice, kept in the user file: each one's
        // files of the in-place types are listed where they are, never moved or changed.
        const std::vector<std::string>& folders() const { return folders_; }
        void addFolder(const std::string& folder); // throws std::invalid_argument for one that is not a folder
        // Publishes every item to `listing` at each rescan from now on, and now (RFC 0052).
        void publishTo(const std::shared_ptr<ItemListing>& listing);
        void removeFolder(const std::string& folder);

    private:
        void readUser();
        void writeUser() const;
        std::filesystem::path home_, libraries_, cache_;
        std::vector<Control::InstalledLibrary> installed_;
        // Safe type IDs declared by non-init dotted library parts.
        std::map<std::string, std::set<std::string>> installed_type_declarations_;
        std::vector<Control::LibraryItem> items_;
        std::vector<Control::LibraryItem> allItems_;
        std::vector<std::string> favorites_, recent_, hiddenTags_, folders_;
        std::map<std::string, std::string> tagColors_;
        struct Index; // RFC 0023 step 5: the SQLite cache of what was read
        std::unique_ptr<Index> index_; // opened at the first rescan
        struct Extraction;
        std::unique_ptr<Extraction> extraction_; // started when a file first needs its extractor
        std::weak_ptr<ItemListing> listing_;      // where each rescan publishes what oscairn.assets draft 5 lists
        void publish() const;
    };

    // RFC 0052: what oscairn.assets draft 5's list reads, from any thread and apart from the Session, which may be inside a
    // call to the plugin: the session's library's items at its last rescan, or a library the list opened before the
    // session did, for it to take (Session::library).
    struct ItemListing
    {
        std::mutex lock;
        std::shared_ptr<const std::vector<Control::LibraryItem>> listed; // null: nothing published yet
        std::unique_ptr<Library> opened;
    };
    // What to list from: the last published, else a library opened now and kept in listing.opened.
    std::shared_ptr<const std::vector<Control::LibraryItem>> listedItems(const std::shared_ptr<ItemListing>& listing);
    // RFC 0052: a dormant item (of a type not installed yet) has a direct .json document in its folder
    // with a valid format, positive integer version, and info block matching `expectedId` (when non-empty).
    std::optional<std::filesystem::path> dormantDocument(const std::filesystem::path& folder, const std::string& expectedId = {});
    Control::PerformanceInfo readDormantInfo(const std::filesystem::path& file);
    // assets.items and the list call over a library's items: those of `type` at most maxVersion (0: any) whose fields fit
    // oscairn_item_t, in its order, at most OSCAIRN_ITEMS_MAX. Throws std::invalid_argument for a type not known.
    Control::AssetItems assetItemsOf(const std::string& type, uint32_t maxVersion, const std::vector<Control::LibraryItem>& all);
    // RFC 0052: whether an item's fits (LibraryItem::fits) keep it for a filter field's plain value; without the field, every value.
    bool itemFits(const std::string& fits, const std::string& field, int64_t value);

    // What an extractor answered (RFC 0023 step 4), checked as the untrusted text it is: one JSON
    // object, its identity a SHA-256 in lowercase hex (required for a payload identity), its fields
    // text or numbers of at most 256 bytes of UTF-8 with no control characters, each once. Fields
    // the type does not declare are dropped; anything else wrong throws.
    struct ExtractorAnswer { std::string identity; std::vector<std::pair<std::string, std::string>> fields; };
    ExtractorAnswer readExtracted(const std::string& answer, const ItemType& type);

    // The platform's folder for Oscairn's user data: OSCAIRN_DATA_HOME, else Application Support
    // on macOS, else XDG_DATA_HOME or ~/.local/share.
    std::filesystem::path dataHome();
    // A new folder name in the data folder for an install's or export's unpacked files (`kind`
    // "install" or "export"): ".<kind>-<this process's ID>-<random>", nothing made yet.
    std::filesystem::path stagingFolder(const char* kind);
    // Such folders in `home` left by a process that is gone (an install killed or crashed) are
    // removed, and those of another form older than a day; one of a process still running never.
    // Only real folders directly in `home` whose names have that form; links are not followed.
    void removeStaleStaging(const std::filesystem::path& home);
    // Whether the wall clock is known to be right (RFC 0035's time state): OSCAIRN_TIME says
    // "known" or "unknown" where a supervisor keeps the state; otherwise the clock is trusted, as
    // on a desktop, unless it reads before the floor.
    bool timeKnown();
    // "#rrggbb" in hex digits, or empty: a Performance's color.
    bool validColor(const std::string& color);
    // A Sound's or Performance's content hash: SHA-256 over its document without the info block,
    // then each file of its plugins' saved state (nodes/) by path with its own SHA-256, in path
    // order. Names, tags and revisions are not contents; plugins' state is. The second form is
    // what the writer uses, from the document text it is about to write without its info.
    std::string contentHash(const std::filesystem::path& file);
    std::string contentHash(std::string_view documentWithoutInfo, const std::filesystem::path& nodes);
    // The file's as if its document were text, info block and all (an item compared as another writer would write it).
    std::string contentHashOf(const std::string& text, const std::filesystem::path& file);
    // RFC 0052's managed-item hash: the document without its info, then every other file in the
    // item's folder by path and its own SHA-256, in path order.
    std::string managedContentHash(const std::filesystem::path& file);
    // The info block of an item's document (format names which, and the type reading that format
    // the document version it takes, RFC 0023); throws on a bad one.
    Control::PerformanceInfo readInfo(const std::filesystem::path& file, const std::string& format);
    // The same from the document's text; needId false takes an empty ID (a document not saved yet).
    Control::PerformanceInfo readInfo(std::string_view document, const std::string& format, bool needId = true);
    // An info block as the documents hold it.
    std::string infoJson(const Control::PerformanceInfo& info);
    // Replaces a document's info block with this one, keeping the rest byte for byte.
    void writeInfo(const std::filesystem::path& file, const Control::PerformanceInfo& info);
    // Writes a whole file through a temporary beside it, moved in once complete: a reader sees the
    // old file or the new one, never half of either.
    void writeAtomically(const std::filesystem::path& file, const std::string& text);
}
