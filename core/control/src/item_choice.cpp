// SPDX-License-Identifier: AGPL-3.0-or-later
//
// RFC 0052's host-drawn item pickers: assets.chosen and assets.choose, a choice as an edit with
// its undo and redo, and the mode rule (a picker with a filter hands its plugin the built-in when
// the filter parameter moves to a value its item does not fit, and the value's last choice when
// there is one). Everything here runs on the control thread; the plugin's set_item and get_item
// are main-thread calls, so the audio thread never waits for them (the plugin plays its own
// built-in for a mode its item does not fit from the block the mode changes in).
#include "oscairn/session.h"
#include "oscairn/item_types.h"
#include "oscairn/layout.h"
#include "oscairn/library.h"

#include <algorithm>
#include <cmath>
#include <cstdio>
#include <stdexcept>

namespace oscairn
{
    namespace
    {
        using Ref = std::pair<std::string, std::string>; // {id, sha256}; empty: the built-in

        // The load rule's pick (RFC 0052, "Which item a state gets") among the installed items of `type` up to
        // `maxVersion`, in assets.items' order, by its steps up to `last`: the step that found it, 0 for none.
        int pick(const std::string& type, uint32_t maxVersion, const Ref& ref, int last, const std::vector<Control::LibraryItem>& all, Control::LibraryItem& found)
        {
            std::vector<Control::LibraryItem> listed;
            try { listed = assetItemsOf(type, maxVersion, all).items; } catch(const std::invalid_argument&) { return 0; } // a type not known here
            for(int step = 1; step <= last; ++step)
                for(const auto& i : listed)
                    if(step == 1 ? i.id == ref.first && i.hash == ref.second : step == 2 ? i.hash == ref.second : i.id == ref.first) { found = i; return step; }
            return 0;
        }

        oscairn_item_t itemOf(const std::string& type, const Control::LibraryItem& i)
        {
            oscairn_item_t out{};
            // assetItemsOf keeps only what fits each field with its NUL.
            std::snprintf(out.type, sizeof out.type, "%s", type.c_str());
            std::snprintf(out.id, sizeof out.id, "%s", i.id.c_str());
            std::snprintf(out.name, sizeof out.name, "%s", i.name.c_str());
            std::snprintf(out.sha256, sizeof out.sha256, "%s", i.hash.c_str());
            std::snprintf(out.library, sizeof out.library, "%s", i.library.c_str());
            std::snprintf(out.path, sizeof out.path, "%s", i.path.c_str());
            out.version = i.version;
            return out;
        }
    }

    const std::vector<LayoutPicker>& Session::pickersOf(NodeId node)
    {
        const auto& host = graph_.host(node);
        if(const auto it = pickers_.find(node); it != pickers_.end() && it->second.first == &host) return it->second.second;
        const auto& d = host.descriptor();
        auto& entry = pickers_[node];
        entry = {&host, layoutPickers(d.path, d.id)};
        return entry.second;
    }

    std::vector<Control::ItemChoice> Session::chosenItems(NodeId node)
    {
        if(!nodes_.count(node)) throw std::invalid_argument("no node " + std::to_string(node));
        library().collect();
        const auto& all = library().allItems();
        std::vector<ItemChoice> out;
        for(const auto& p : pickersOf(node))
        {
            ItemChoice c{p.id, p.type};
            auto& host = graph_.host(node);
            std::optional<Ref> current;
            try { current = host.getItem(p.id); } catch(const std::exception&) {} // a plugin that cannot say plays its built-in
            if(current)
            {
                c.builtIn = false; c.id = current->first; c.sha256 = current->second; c.name = current->first;
                Control::LibraryItem found;
                if(pick(p.type, 0, *current, 2, all, found)) c.name = found.name;
            }
            else c.name = p.none;
            if(const auto s = choiceStates_.find({node, p.id}); s != choiceStates_.end()) c.state = s->second;
            if(p.param != CLAP_INVALID_ID && hasParameter(node, p.param)) c.filterValue = std::llround(host.parameterValue(p.param));
            out.push_back(std::move(c));
        }
        return out;
    }

    void Session::chooseItem(NodeId node, const std::string& picker, const std::string& id, const std::string& sha256)
    {
        if(!nodes_.count(node)) throw std::invalid_argument("no node " + std::to_string(node));
        const auto& list = pickersOf(node);
        const auto p = std::find_if(list.begin(), list.end(), [&](const LayoutPicker& x) { return x.id == picker; });
        if(p == list.end()) throw std::invalid_argument("no item picker " + picker + " in the node's layout");
        const auto picked = *p; // pickersOf's list may be read again below
        if(id.empty() != sha256.empty()) throw std::invalid_argument("an item is chosen by its id and sha256, the built-in by both empty");
        record(); // an edit waiting for its step comes first
        library().collect();
        auto& host = graph_.host(node);
        Control::LibraryItem found;
        if(!id.empty() && !pick(picked.type, picked.maxVersion, {id, sha256}, 2, library().allItems(), found))
            throw std::invalid_argument("no installed " + picked.type + " item " + id + " for the picker " + picker);
        auto step = std::make_shared<ChoiceStep>();
        step->node = node; step->picker = picked.id; step->type = picked.type;
        try { if(const auto now = host.getItem(picked.id)) step->before = *now; } catch(const std::exception&) {}
        step->after = id.empty() ? Ref{} : Ref{found.id, found.hash};
        step->mapBefore = itemChoices_.count(node) ? itemChoices_.at(node) : std::vector<StoredChoice>{};
        step->mapAfter = step->mapBefore;
        if(picked.param != CLAP_INVALID_ID && hasParameter(node, picked.param))
        {
            const int64_t value = std::llround(host.parameterValue(picked.param));
            auto& m = step->mapAfter;
            std::erase_if(m, [&](const StoredChoice& c) { return c.picker == picked.id && c.value == value; });
            if(!id.empty()) m.push_back({picked.id, value, picked.type, found.id, found.hash});
            std::sort(m.begin(), m.end(), [](const StoredChoice& a, const StoredChoice& b) { return std::tie(a.picker, a.value) < std::tie(b.picker, b.value); });
            if(m.size() > 64) throw std::invalid_argument("a node keeps at most 64 item choices");
        }
        try
        {
            if(id.empty()) host.setItem(picked.id, picked.type, nullptr);
            else { const auto item = itemOf(picked.type, found); host.setItem(picked.id, picked.type, &item); }
        }
        catch(const std::exception& e) { throw std::runtime_error(e.what()); } // the plugin's refusal: nothing changed
        if(step->mapAfter.empty()) itemChoices_.erase(node); else itemChoices_[node] = step->mapAfter;
        choiceStates_.erase({node, picked.id});
        Step s;
        s.label = nodes_.at(node) + ": " + (picked.label.empty() ? picked.id : picked.label) + " '" + (id.empty() ? picked.none : found.name) + "'";
        s.choice = std::move(step);
        push(std::move(s));
        baseline_ = std::make_shared<const Model>(model()); // the map changed with the step, not as a step of its own
        markEdited(node);
    }

    std::string Session::handItem(NodeId node, const LayoutPicker& picker, const Ref& item, bool fallback)
    {
        auto& host = graph_.host(node);
        if(item.first.empty()) { host.setItem(picker.id, picker.type, nullptr); return "ok"; }
        library().collect();
        Control::LibraryItem found;
        const auto step = pick(picker.type, picker.maxVersion, item, fallback ? 3 : 2, library().allItems(), found);
        // The load rule's report (RFC 0052): "<part>: <plugin>'s <type name> ...".
        auto partName = nodes_.at(node);
        for(const auto& p : parts_) if(nodesOf(p).count(node)) { partName = p.name; break; }
        const auto type = itemType(picker.type);
        const auto who = partName + ": " + host.descriptor().name + "'s " + (type ? type->name : picker.type);
        if(step)
        {
            const auto i = itemOf(picker.type, found);
            host.setItem(picker.id, picker.type, &i);
            if(step < 3) return "ok";
            notices_.push_back(who + " '" + found.name + "' has changed since this was saved; the installed one plays");
            return "changed";
        }
        host.setItem(picker.id, picker.type, nullptr);
        notices_.push_back(who + " '" + item.first + "' is not installed; " + picker.none + " plays");
        return "missing";
    }

    bool Session::applyChoice(const ChoiceStep& step, bool undoing)
    {
        const auto& item = undoing ? step.before : step.after;
        const auto& map = undoing ? step.mapBefore : step.mapAfter;
        if(nodes_.count(step.node) && graph_.contains(step.node))
        {
            const auto& list = pickersOf(step.node);
            const auto p = std::find_if(list.begin(), list.end(), [&](const LayoutPicker& x) { return x.id == step.picker; });
            LayoutPicker picker;
            if(p != list.end()) picker = *p; else { picker.id = step.picker; picker.type = step.type; }
            try
            {
                const auto state = handItem(step.node, picker, item, true);
                if(state == "ok") choiceStates_.erase({step.node, picker.id}); else choiceStates_[{step.node, picker.id}] = state;
            }
            catch(const std::exception& e)
            {
                notices_.push_back(nodes_.at(step.node) + " refused to " + (undoing ? "undo" : "redo") + " its " + step.picker + " choice: " + e.what());
                return false;
            }
            if(map.empty()) itemChoices_.erase(step.node); else itemChoices_[step.node] = map;
        }
        baseline_ = std::make_shared<const Model>(model());
        return true;
    }

    void Session::watchModes()
    {
        const auto frames = framesProcessed_.load(std::memory_order_acquire);
        for(const auto& [node, name] : nodes_)
            for(const auto& p : pickersOf(node))
            {
                if(p.param == CLAP_INVALID_ID || !hasParameter(node, p.param)) continue;
                const double value = graph_.host(node).parameterValue(p.param);
                const auto [seen, added] = modes_.try_emplace({node, p.id}, ModeSeen{value, frames, false});
                if(added) continue; // as it opened: its plugin's state already agrees
                auto& m = seen->second;
                if(m.value != value) { m = {value, frames, true}; continue; }
                // A block has played the value since it was sent: the plugin's set_item now sees the new mode.
                if(m.pending && frames > m.frames) { m.pending = false; applyMode(node, p, std::llround(value)); }
            }
    }

    void Session::applyMode(NodeId node, const LayoutPicker& picker, int64_t value)
    {
        auto& host = graph_.host(node);
        std::optional<Ref> current;
        try { current = host.getItem(picker.id); } catch(const std::exception&) { return; }
        try
        {
            if(const auto c = itemChoices_.find(node); c != itemChoices_.end())
                for(const auto& entry : c->second)
                    if(entry.picker == picker.id && entry.value == value)
                    {
                        if(current && current->first == entry.id && current->second == entry.sha256) return;
                        const auto state = handItem(node, picker, {entry.id, entry.sha256}, false); // the mode's model, by steps 1 and 2
                        if(state == "ok") choiceStates_.erase({node, picker.id}); else choiceStates_[{node, picker.id}] = state;
                        return;
                    }
            if(!current) return;
            library().collect();
            Control::LibraryItem found;
            if(pick(picker.type, 0, *current, 2, library().allItems(), found) && !itemFits(found.fits, picker.field, value))
            {
                host.setItem(picker.id, picker.type, nullptr); // the built-in for a mode its item does not fit
                choiceStates_.erase({node, picker.id});
            }
        }
        catch(const std::exception& e) { notices_.push_back(nodes_.at(node) + " refused its " + picker.id + " choice for the new mode: " + e.what()); }
    }
}
