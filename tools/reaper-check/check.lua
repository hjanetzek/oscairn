-- REAPER's side of tools/reaper-check (check.sh runs it twice). PHASE=new: a track with Oscairn as FORMAT ("CLAP" or
-- "VST3"), two notes, a render, Slider 1 automated, a second render, the project saved. PHASE=reopen: the saved project
-- in a new REAPER, rendered again. Renders and log.txt go to OUT; compare.py checks them.
local out, format, phase = os.getenv("OUT"), os.getenv("FORMAT"), os.getenv("PHASE")
local log = io.open(out .. "/log.txt", "a")
local function say(s) log:write(phase .. ": " .. s .. "\n") log:flush() end
local function render(name)
  reaper.GetSetProjectInfo_String(0, "RENDER_FILE", out, true)
  reaper.GetSetProjectInfo_String(0, "RENDER_PATTERN", name, true)
  reaper.GetSetProjectInfo(0, "RENDER_SRATE", 48000, true)
  reaper.GetSetProjectInfo(0, "RENDER_BOUNDSFLAG", 1, true) -- the whole project
  reaper.GetSetProjectInfo_String(0, "RENDER_FORMAT", "evaw", true) -- WAV
  reaper.Main_OnCommand(42230, 0) -- render with these settings, the dialog closed after
  say("rendered " .. name)
end
local project = out .. "/saved.rpp"
local ok, err = pcall(function()
  if phase == "reopen" then
    reaper.Main_openProject("noprompt:" .. project)
    local _, name = reaper.TrackFX_GetFXName(reaper.GetTrack(0, 0), 0, "")
    say("reopened " .. name)
    render("second")
    return
  end
  reaper.InsertTrackAtIndex(0, true)
  local track = reaper.GetTrack(0, 0)
  local fx = reaper.TrackFX_AddByName(track, format .. ": Oscairn", false, -1)
  if fx < 0 then error("no " .. format .. " Oscairn") end
  local _, name = reaper.TrackFX_GetFXName(track, fx, "")
  local _, slider = reaper.TrackFX_GetParamName(track, fx, 8, "")
  say(name .. ", " .. reaper.TrackFX_GetNumParams(track, fx) .. " parameters, the 9th " .. slider)
  if slider ~= "Slider 1" then error("parameter 8 is " .. slider) end
  local item = reaper.CreateNewMIDIItemInProj(track, 0, 3, false)
  local take = reaper.GetActiveTake(item)
  local function at(t) return reaper.MIDI_GetPPQPosFromProjTime(take, t) end
  reaper.MIDI_InsertNote(take, false, false, at(0.5), at(1.0), 0, 60, 100, true)
  reaper.MIDI_InsertNote(take, false, false, at(1.5), at(2.5), 0, 67, 100, true)
  reaper.MIDI_Sort(take)
  render("noauto")
  -- Slider 1 (part 1's level) up until 1.2 s, down to 0 at 1.6 s: the second note is silent.
  local env = reaper.GetFXEnvelope(track, fx, 8, true)
  reaper.InsertEnvelopePoint(env, 0, 1, 0, 0, false, true)
  reaper.InsertEnvelopePoint(env, 1.2, 1, 0, 0, false, true)
  reaper.InsertEnvelopePoint(env, 1.6, 0, 0, 0, false, true)
  reaper.Envelope_SortPoints(env)
  render("first")
  reaper.Main_SaveProjectEx(0, project, 0)
  say("saved")
end)
if not ok then say("ERROR " .. tostring(err)) end
say("done")
log:close()
if phase == "new" then reaper.Main_openProject("noprompt:" .. project) end -- unchanged, so quitting asks nothing
reaper.Main_OnCommand(40004, 0) -- quit
