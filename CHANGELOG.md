# Changelog

What changed in each GCarve desktop release, newest first. Downloads are on the [releases page](https://github.com/gworkshopapps/gcarve/releases).

## 0.1.91 (2026-12-28)

**Toolpaths you turned off were still written to the G-code file. Please export such files again.**

- **Safety: a toolpath switched off in the list no longer gets into the G-code.** Up to 0.1.90 the eye beside a toolpath only hid it on the screen and in the simulation. The exported files still contained it, so the machine could cut something you had switched off. Now it stays out of every file: export, air cut and ghost run, Send to GCarve Control, Jobs, the setup sheet, the command line and AI assistants. What is left out is named.
- **Please check files you exported before.** If toolpaths were switched off when you exported, those files contain them. Export them again with this version.
- **The export window shows your toolpaths with tick boxes.** Only the ticked ones go into the files. Switched-off ones start unticked; you can still tick them.
- **Export just one toolpath:** right-click it in the list › Export Only This Toolpath….
- **One file per toolpath:** a new box in the export window, also where two toolpaths in a row use the same bit.
- Exporting a part of the job puts the toolpath's or folder's name into the file name, so the next part does not replace it.
- The setup sheet of a folder export describes that folder only. It listed the whole job.
- In the right-click menus of toolpaths and folders you can type a name again (New folder…, Rename folder). A click into the box closed the menu.
- Switching a toolpath on or off counts as a change to the project, so GCarve asks to save it.

## 0.1.90 (2026-12-28)

- **3D carving: a limit for the finishing bit.** A small ball nose used to finish the whole depth of a carving in one go, also where the roughing bit could not reach. The new field Finishing depth per pass in the 3D toolpath sets the most wood it may take at once: where more is left, it first goes down in steps. 0 = as before.
- **3D carving: rough with several bits.** After the Roughing tool you can add smaller roughing bits. Each one clears only what the bits before it could not reach, in layers of its own pass depth.
- With either of these on, the last roughing layer always goes down to the allowance, also when the depth is no multiple of the pass depth. Existing projects give the same G-code as before.
- Both were checked in the simulator, not on a real machine: watch the first job, and try it with an air cut first.
- Updating: when another program (a virus scanner, a backup) holds the GCarve file for a moment, the update waits and tries again, and if it still can't install, it says why.
- The Mac icon has the size of the other icons in the Dock. GCarve Control shows the GCarve icon, too.

## 0.1.89 (2026-12-28)

- **Save As makes a real copy now, also for your account.** After File › Save As with a new name, File › Save to Cloud still saved into the project the copy was made from and replaced it there. Now the copy has no place in your account until you pick one, and the original stays as it is. If a project was replaced this way: the account keeps earlier versions of it (File › Cloud Projects).
- Drawings with millions of toolpath lines show and simulate faster and with much less memory: lines too close together to tell apart are drawn once. The G-code is not changed.

## 0.1.88 (2026-12-27)

- **A board at a fixed spot of the table.** Board / Job Setup has a new line "On the table at": type how far the board's corner is from the zero set on the machine, and every file starts from that zero. Each sheet has its own numbers. The export window, the file and the setup sheet say so. At 0 and 0 nothing changes.
- **Mach3 without home switches.** Two new G-code styles (mm and inch) end at the job's lift height. The normal Mach3 styles end at the machine's own Z zero, and on a router without home switches that can be down in the work. The generic 3020 and 6040 machines use the new style; with another one the export warns.
- New machine in the list: the generic 6040 router with Mach3 (6040Z-S65J).
- **Nesting fits more.** Copies of a part hook into each other, and many different curved parts take about a second instead of a minute.
- Nesting inside a curved offcut with a gap of 0 no longer puts a part over its edge.

If you use "On the table at", open the project only with 0.1.88 or newer: older versions don't know the numbers and leave them out.

## 0.1.87 (2026-12-26)

- **Nesting no longer freezes the program.** A few curved parts could stop it for minutes, above all with 45° or 15° turns or mirroring. Copies of the same part now take a second or less. Many different curved parts still take a while (about 20 seconds for 20 of them), but the window shows how far it is, and Cancel leaves everything where it was.
- **Nested parts no longer overlap.** In some mixes of shapes one part could be laid on top of another. Parts keep at least the gap you set now; parts with very fine edges lie a little wider apart than asked.
- Known limit: when you nest inside a curved offcut with a gap of 0, a part can still end up over the offcut's edge. Set a gap (your bit's width) and it does not happen.
- After deleting one of your account's projects, or without a connection, the project list could say "No cloud projects yet". Nothing was lost. It now says so only when your account is really empty, and otherwise that the list could not be loaded.
- Messages such as "saved", "shared" or an error also show while Simulate is open.

## 0.1.86 (2026-12-25)

A second full check before version 1.0, this time by doing the everyday things and looking for anything that loses work or cuts wrong. Please update.

Your work
- **Safety copies are made while you work.** They used to wait for a 3-second pause, so someone who worked without one had no copy after a crash. Unsaved work in every open tab is in the copy now, not only the one in front.
- In the browser, a safety copy could be cleared without being offered after two crashes in a row.
- **Jobs › New project** no longer replaces a project of the same name with an empty one.
- **One bit changed before the first sign-in on a new computer** no longer replaces your account's own feeds. Only what you changed there wins.
- A project somebody shared with you stays in Shared with Me until it has really arrived.
- Very big projects (over 100 MB unpacked) open again after saving.
- Sign out works without a connection.

Toolpaths and G-code
- **An open toolpath form is always saved into its own toolpath.** After a shape was deleted beside it, OK could write it over another one.
- **Duplicate keeps every copy on its own layer.** Toolpaths for a whole layer (cabinet doors, sign batches, cut plans) could cut a copy the wrong way.
- **A drawing whose own G-code style is not on this computer says so before the export.** It was written as WinCNC under the old style's name.
- Clamps that are taller than safe Z are part of the safety check, and clearing bits are checked against your spindle's limits.
- G-code files that don't say inches or mm are pointed out, with a button to read them as mm.
- Tabs placed by hand go along with Align, Distribute, Nest and typed positions. Toolpaths on a group follow when it is grouped again.
- 3D models: Mirror works at once.

Easier to use
- No connection: starter projects, sharing and shared items say so. They stayed on "Sharing…" or said nothing.
- Send to GCarve in GSketch opens the project (online).
- **Small screens:** Job Setup and the Tool Library were cut off on both sides in languages with long words, and Export's buttons were below the edge. Every window fits or scrolls now, and messages keep their place at the bottom of a small window.
- Saving to your account: type a name, press Enter, done.
- Numbers can be typed with a decimal comma (0,5).
- Ctrl+Y is Redo, beside Ctrl+Shift+Z.
- Deleting a template, your own G-code style or machine, or turning down a shared item asks first.
- Cancel in Job Setup takes back a sheet or unit change made on the way.
- A list row takes a click on its words, and Enter and Esc work in the first field of a window.
- GCarve Control finds a machine plugged in after it was opened, and says when there is none.
- Wide windows such as the machine list scroll on small screens. The light look has no pale marks in GCarve Control.
- Rows can be seen while moving through them with the keyboard, and screen readers get their names.
- All texts are in all 13 languages again. In Korean, Hold and Stop have different names.

## 0.1.85 (2026-12-25)

A full check of the program before version 1.0 found faults nobody had reported yet. They are fixed here. Please update.

G-code
- **Air-cut test: the bit stays above the board whatever is typed in "Raise Z by".** A raise smaller than the board is thick used to go into the wood.
- **Pocket with Ramp entry:** every shape is entered along a ramp. Only the first one was; the others were entered straight down.
- **Tiled exports and merged files** lift the bit first, then travel. With GRBL, Mach and Estlcam styles the first move went up and sideways at once.
- **ShopBot:** a drag knife or ghost run file keeps its cutting moves, and Vectric's own ShopBot posts set the cutting speed.
- A drag knife beside a spinning bit in one tool-change file never gets a spindle-on line.
- A bit without a slot is no longer announced as T1 when another bit is in slot 1.
- A bit with no diameter, or a V-bit with no angle, is refused with a message. It used to hang the program or drill far too deep.
- A work offset (G55 to G59) is no longer written into ShopBot, Roland and Heidenhain files.
- Exported files are written whole or not at all (a full disk left a file cut short).

Your work
- **File › Import of a whole project no longer replaces the open drawing.** It says to use File › Open.
- An empty drawing that is already a saved file is no longer reused for the next file you open (Save then wrote over it).
- Two GCarve windows on one computer each keep their own safety copy.
- Bits and machines changed without a connection are kept at the next sign-in. The account's older copy used to win.
- A bit library file that can't be read is kept as tools.json.bad before a new one is written.

GCarve Control
- **Send to GCarve Control:** the spindle no longer starts and stops before the first "put in the bit" question.
- **Resume from a line** after a lift in machine coordinates (G53) stays up until the file itself goes down.
- After connecting, the machine counts as not homed until it is homed in this session.
- After the computer slept and the controller restarted, buttons work again and nothing waits unseen for Resume.
- Continue is off while the touch plate runs.
- A command with accented letters is not sent (controllers read those bytes as commands of their own).

Also
- Help › How Do I…? "Do it" works for the work offset, rotary, park, merge, turning and rounding topics.
- Windows: an update or a new setup leaves sample files you changed alone.

## 0.1.84 (2026-12-24)

Your work in the account
- **The same project on two computers, or in two browser tabs: a save no longer writes over the other one.** GCarve says when the project was saved somewhere else and asks: keep both, use that one, or replace it.
- Earlier versions: what was written over is kept for 90 days. File › Open, right-click a project › Earlier versions… opens one as a copy or puts it back. Neither these nor a "keep both" copy count toward your plan's limits.
- Pressing Save again while a save is still on its way saves your newest changes.
- Big projects on a slow connection are saved too. After 30 seconds GCarve used to give up.

In the browser
- The safety copy for "Restore unsaved work?" is on the disk at once, also when the whole browser stops. Drawings over 5 MB have one now too.

Updates (desktop app)
- **Install update works on slow connections.** It used to give up after 30 seconds. Now it shows how far it is, goes on where it stopped when the connection breaks, and can be cancelled.
- The file's size and checksum are checked before anything is installed.
- To get this version, Install update still works the old way: if it gives up, use the download page once more.

## 0.1.83 (2026-12-24)

**Please update if you run your machine with GCarve Control: this release is about Stop.**

GCarve Control
- Stop now always goes out at once, whatever is still waiting to be sent. No line of the job follows it.
- **GCarve says so if the machine doesn't answer.** When nothing shows within about a second that the Stop arrived, or the connection breaks while the machine moves, a red bar across the window tells you to use the stop button on the machine itself. Before, the screen said nothing.
- On a connection that had stopped working, GCarve Control could stand still for a while, and Stop with it. It no longer waits for the port.
- Pressing Stop several times no longer puts off the reset that stops the spindle.
- STOP works with a window such as Machine settings open.
- Start, jogging and typed commands wait until the Stop has arrived.
- The computer no longer goes to sleep by itself while a job runs (desktop app). If it did sleep, because the lid was closed for example, the job is held when it wakes, and GCarve asks you to look at the machine first: it may have run on for a moment and then stopped in the cut. It goes on only when you press Resume.
- In the browser: after a board that didn't answer, connecting again works without reloading the page.

GCarve
- After a crash, the safety copy holds your last change, also when the mouse didn't move after it.

The stop button on the machine is still the real one: keep it in reach. Not run on a real machine: tested against simulated controllers and ports that were full, slow, silent and unplugged.

## 0.1.82 (2026-12-24)

**Please update: this release fixes faults that could cut in the wrong place.** Another full review of GCarve, every fault proven with a test before it was fixed. If you have files from an older version for a job like the ones below, export them again before you cut.

Cutting
- Two pockets with a thin wall between them: the bit could go from one to the other straight through the wall.
- Ghost runs and air cuts go above the thickest sheet. With sheets of different thickness, the bit could go down into the thicker one.
- G-code styles with a tool changer write one file per sheet, per tile and for an inlay's plug. They were one program that went straight on to a board that wasn't there yet.
- Tool changer: every bit has one number of its own. A bit without a slot could get another bit's number.
- After a bit change, the file lifts before it goes sideways.
- Uploaded Vectric posts (.pp): the spindle starts in styles that keep M3 in a block of its own (Shapeoko, X-Carve, OpenBuilds and others), cuts run at the cutting feed instead of the plunge feed, and arcs without a center are written as lines. **If you uploaded a .pp file, upload it again.** GCarve warns when a style never starts the spindle.
- Lead-ins never swing into the part or the part beside it. Tabs that reach over the start of a cut are whole, and none sits on a lead-in.
- Onion skin: holes are freed before the outline round them, and no copy of an array comes loose before the last one is cut.
- Pockets with a stepover over 50 % and bored holes wider than two bits leave nothing standing in the middle.
- Adaptive clearing keeps islands inside islands and cuts holes hardly wider than the bit.
- Moldings round a closed frame: the first corner is right too.
- Tiling keeps the cuts along the board's two ends.
- Speeds follow each sheet's own material. 3D toolpaths and imported G-code keep to the sheet they are set to.
- Imported G-code: "T1M6" without a space is a bit change, and a bit called up early is the next one. Merged files no longer cross the wood between two pieces of a cut.

Your work
- Editing a bit in a project from somebody else no longer replaces your whole bit library.
- Deleting a vector or a layer keeps 3D toolpaths and imported G-code.
- Export, Job Setup and other windows close with their drawing. They could write one drawing's settings or files over another's.
- A copied toolpath cuts the copy, and only the copy. Tabs placed by hand move with their shape.
- Nesting onto more sheets never puts parts on top of what is already there.
- Undo brings back the pictures of a removed sheet.
- Discard while quitting, then Cancel: nothing is lost.
- Quitting right after changing a bit or a setting keeps the change.
- Enter on a Cancel button cancels. Esc on "Restore unsaved work?" no longer throws that work away.
- Sizes typed as fractions follow their unit: 1/2mm and 1/2' were read wrong. 4 1/2" and 4'6" work now.

Opening files
- PDF and Illustrator pages stored in several pieces come in whole and at the right size. SVG files sized "100%" come in at their real size.
- DXF and DWG: mirrored parts are in the right place, and the paper layout (border, title block) is left out.
- VCarve projects: the start depth of profiles, pockets and drills counts. Carbide Create projects: a V-carve keeps its maximum depth.
- Ball nose bits from Vectric and Fusion libraries come in as ball nose bits.

Not run on a real machine: the files were checked in the simulator and by reading them back.

## 0.1.81 (2026-12-23)

**Several sheets with different work offsets: please update.** If one project has sheets set to different work offsets (Board / Job Setup › Work offset, G54 to G59), every exported file got the first sheet's offset. A sheet meant for the second station would have cut at the first one. Now every file uses its own sheet's offset. Projects with one sheet, or the same offset on all sheets, were right.

If you have such files from an older version, export them again before you cut.

Fixed
- Work offset: every sheet's files use that sheet's own offset. Styles that write one file with tool changes now write one file per offset.
- "Park the bit at" uses each sheet's own position. It used the open sheet's for all of them.
- The safety check before an export looks at every sheet, not only the open one. Findings on another sheet start with its name.

Changed
- Board / Job Setup: "Where you zero the machine" is now called "Workpiece zero". It means the zero point on your board, not the machine's own zero.

## 0.1.80 (2026-12-23)

**3D carving lifts far less.** The bit used to go up at the end of every row, even with the next row right beside it. Now it stays down when the way is clear, and lifts only to cross a high part of the model or to reach another area.

Before you cut: 3D toolpaths move differently than before, also in projects you already have. Look at the job in Simulate and make a small test cut first. This was tested with the simulator and by reading the finished G-code back, not in real wood.

New
- 3D roughing: Roughing path offers Rows (back and forth) or Laps following the model (round its shape at each depth, from the inside out).

Fixed
- 3D roughing and finishing stay down between cuts. On our sample carvings roughing takes about half the calculated time.
- A slow click into a number box selects the whole value, so typing replaces it.
- Chinese, Japanese and Korean text sits at the right height in its buttons and boxes.

Good to know
- On deep 3D jobs, keep the roughing stepover well under 90 %. At that setting the bit can briefly meet about a third more wood than in a full-width cut.

## 0.1.79 (2026-12-22)

Please update if you run a machine with GCarve Control or export files with several bits. These fixes come from a review of the code. They were tested with the built-in simulator and automatic tests, not on a real machine, so watch the first run closely.

Machine safety
- After a tool change, Continue lifts the bit first, goes back over the spot where the program stopped, then carries on with the program's units and feed. Before, the bit could move sideways at the height where you touched it off.
- Start refuses a file that would cut with the spindle stopped after a tool change.
- Machines without homing, or unlocked without homing: Park, Go to X0 Y0 and Resume no longer use machine positions that mean nothing there.
- If the controller restarts or may have lost its position, GCarve Control asks you to set zero again before the next Start.
- The window can't be closed while a job runs, and quitting stops the machine first. Before, the spindle could stay on in the wood.
- Pressing Disconnect right after Stop still sends the stop.
- Esc stops the machine while you type in the command box too.
- Follow the surface: files in millimetres keep their units, and the first move no longer goes sideways at Z0. Probing that lost its connection does not go on by itself.
- Plasma: the torch lifts before the first sideways move.
- Names with brackets in them, such as "Cut out (skin)", no longer break the comments in the G-code, which some controllers refuse.

Your work
- Restoring after a crash opens its own tab. Before, the next Save could write over another project.
- Cancelling Save As no longer closes the tab later without asking, and changes made while the save window was open still count as unsaved.
- Two cloud saves at the same time no longer mix up their projects. A cloud save that is refused says why.
- Saving keeps the old file until the new one is complete, so a full disk no longer costs you both.
- Save As no longer offers to write over a VCarve .crv file.
- Quitting at "Restore unsaved work?" keeps the saved copy.
- Very large projects open again after saving.
- The browser warns about unsaved work in every language.

Fixed
- Windows: starting GCarve twice quickly no longer switches the PC to slow drawing for good.
- The AI Assistants switch can be turned off and on again without "port busy".
- CSV cut lists are nested in every language.
- GCarve Control's Stop and Resume buttons and the new messages are in all 12 other languages.

Changed
- The update window opens by itself only for urgent updates like this one. The Update button in the top bar still shows for every update.

## 0.1.78 (2026-12-21)

Safety
- GCarve Control: the arrow and Page Up / Page Down keys no longer move the machine unless you turn on "Keyboard jogging" under the jog buttons. It is off to start with, so if you jog with the keyboard, turn it on once; GCarve Control remembers it. While it is on, the top bar says so. The keys never move the machine while you type, while a dialog is open, or while the pointer is over the console or the file list. Space (hold / resume) and Esc (stop) work as before.
- Send to GCarve Control asks first when the safety check finds a problem: it lists what it found, and nothing is sent until you choose Export anyway.

New
- GCarve Control: drag the console's top edge to make it taller or shorter. The height is remembered.
- GCarve Control: the arrow and Page keys scroll the console while the pointer is over it.

Fixed
- GCarve Control comes up in the language you chose for GCarve. It was always in English.

## 0.1.77 (2026-12-20)

Changed
- Suggested feeds for plastic and aluminum on mid-size, hobby and desktop machines are higher: they were low enough to melt plastic or make the bit rub. The new numbers follow what the makers and users of such machines publish. Wood is unchanged. Toolpaths with automatic feeds in these materials get the new feeds when you open the project, so check them before you cut.
- A bit maker's chip load that is already gentle is no longer lowered below GCarve's own number for your machine, so some small bits get a faster suggested feed.

Fixed
- Chip load meter: a bit whose maker gives one number instead of a range has a proper range now, and small ranges no longer read "0.001–0.001".
- When a feed is too high and the range was lowered for your kind of machine, the message says so.

## 0.1.76 (2026-12-20)

Fixed
- V-carving with a flat depth and no clearance tool: the V-bit's passes over the floor were so far apart that they left ridges. They are now close enough for a flat floor. On a big floor this takes longer, so GCarve tells you the time and suggests a clearance end mill; past about an hour of floor the passes get wider again and the message gives the height of the ridges.
- A Carbide Create (.c2d) file with leftover data after the project opens, with a note to check that everything is there.
- Opening an OpenSCAD file (.scad) says what to export from OpenSCAD instead.

## 0.1.75 (2026-12-19)

New
- V-Carve with a flat depth takes several clearance tools: the largest end mill clears the floor, each smaller one cuts only what is left, then the V-bit does the walls. One toolpath, one flat depth, one file per bit. VCarve projects (.crv) with several clearance tools open that way too.
- Inlay Wizard: "Gap between the boards" sets the space left for the saw.

Fixed
- Inlay Wizard (V-bit): the plug now goes into the pocket to its full depth, less the glue gap, and its points stay sharp. Before, it went in only as far as the glue gap (half way with the suggested numbers), and the rest of its wall was rounded at the points. If you made an inlay with an older version, make it again from your original shape.
- V-carving with a flat depth and a clearance tool: where the end mill did not fit, thin ridges were left on the floor. The V-bit now clears them.
- V-carving with a clearance tool: the end mill now always goes before the V-bit, works down in its own pass depth, and clears to the start depth before it cuts the floor.
- Copying a toolpath to another project keeps its clearance tool.
- DXF files of 3D models with an empty value in them open instead of showing "no 3D faces in the file".
- Undoing a new toolpath while its settings are open no longer stops the app.
- Uploading a post-processor saved as UTF-16 works, and a zipped font with stray files in it opens.

Improved
- Files GCarve can't open (SketchUp, Vectric Aspire, Parasolid, HEIC photos and others) say what to export instead.

## 0.1.74 (2026-12-18)

New
- V-bit inlays: the plug is now carved in a narrow channel around its own shape and cut free with tabs, instead of clearing a whole box around it. Less time and less wasted wood. New Toolpath > Inlay opens the Inlay Wizard, which puts the plug on its own sheet. Inlay toolpaths in older drawings keep the old method: make the inlay again to use the new one.
- 3D Models > From selected vectors: turns closed shapes into a raised 3D shape with a round, angled or flat profile, ready to combine with other models and cut with a 3D toolpath.
- Machines: Carbide 3D Nomad 883 and Nomad 883 Pro.

Fixed
- V-carving with a flat depth: sharp corners after a long straight run were cut up to about 0.05 in too shallow. They now reach their full depth.
- Opening a file that cannot be read (a network drive that timed out, for example) shows a message instead of closing the app.
- DXF files made of tens of thousands of loose lines open quickly instead of appearing to hang.

Improved
- The PRO badge and the tool strip arrows are tidier.

## 0.1.73 (2026-12-17)

Fixed
- Inlay toolpath: the plug is now exported in its own files, named PLUG, with a note to cut it from a second board. Before, the pocket and the plug were written into the same file for each bit, at the same place on the board. If you exported an Inlay toolpath with an older version, export it again.

## 0.1.72 (2026-12-17)

Fixed
- GCarve Control: a running job no longer stalls when the Control window is covered, minimized or loses focus. The program is now fed to the machine in the background, whatever the window is doing.

New
- GCarve Control: an in / mm switch above the position read-out. Positions, jog steps, jog feed, the touch plate, program ranges, Machine settings and the spoilboard surfacing box follow it. The program's own units are not changed.

Improved
- Sheet tabs: switching to a sheet whose board is much smaller than the one you were on (an inlay plug beside a full sheet, for example) now zooms to that board instead of leaving it as a speck in the corner.

## 0.1.71 (2026-12-16)

New
- Smaller save files: GCarve now saves projects (.tlp) and job templates (.tlpt) compressed, usually 10 to 25 times smaller. The file ending stays the same, and GCarve opens both compressed and older uncompressed files.

Note
- GCarve 0.1.69 and older cannot open a project saved by 0.1.71. Update every computer you move projects between (0.1.70 and later open both kinds).

## 0.1.70 (2026-12-16)

New
- GCarve Control: Start turns into a red Stop while a job runs, with Hold / Resume beside it, so starting and stopping happen in one place. After a stop, "Resume from line N" opens the start check set to carry on a little before where it stopped.
- A new version is hard to miss: the update box opens by itself when GCarve starts and a newer version is out, and the top bar shows a solid "Update GCarve" button until you install it.
- GSketch models saved by GSketch 0.1.35 and later (compressed .gsk files) open and import like the older ones.

Fixes
- Resize handles now snap with a corner handle too. A corner keeps the proportions and used to slide past the snap point, so snapping looked switched off; only Shift-drag and the side handles showed it.

## 0.1.69 (2026-12-16)

New
- Sheet tabs have a fuller right-click menu: the sheet's board size and vector count on top, then Rename, Board Size and Settings, Add a Sheet After This One, Duplicate Sheet (board, vectors and their toolpaths), Make a Back Side, Move Left / Right, Show All Sheets, and Remove Sheet (undoable).
- Dragging a resize handle of the selection snaps its edge to points, edges and the grid of other vectors, like moving does. Snap settings › "Resize handles snap to objects" turns it off.
- Hold Shift while dragging a selection to keep it on one axis (left-right or up-down).

Fixes
- Typing a new value into a number box (board thickness, sizes, depths, feeds) now replaces the old one: a click into the box selects what is in it. Before, the new digits were added to the old number ("0.7500.5"), and OK kept the old value without saying so.
- A value GCarve can't read is outlined, the dialog names it beside OK, and OK waits until it is fixed. It used to keep the old value silently.
- Renaming a sheet works again: Enter takes the new name, and there is now a tick and a cross beside the box. The same name box is used for toolpath folders, cloud folders, and renaming cloud projects and templates. In most of them Enter did nothing before.
- Exported files follow the toolpath list: a new file starts whenever the bit changes, so the file numbers are the cutting order. A clearing pass and a later cut-out with the same bit used to share one file, which could free the parts too early. To keep one file per bit, tick "Merge toolpaths that share a bit" in Job Setup.
- Export: a "Raise Z by" or tile size that can't be read stops the export. A mistyped air-cut height used to give a file raised only 0.001 in.
- GCarve Control: "Start from line" waits for a real line number (unreadable text used to start from line 1), Surface the Spoilboard needs every box filled in (an empty spindle speed gave M3 S0), and Machine Settings outlines values it can't read.
- Tool Library: a material preset is not saved with a feed, pass depth or spindle speed it can't read (it used to save 100, 50, 0.25 and 18000), and clearing the Flutes box no longer sets 2 flutes.
- Jobs: the Notes box can be typed in. Trace: a width confirmed with Enter is the width used. Spin boxes outline text they can't read instead of dropping it, and a click selects their value. Esc in a layer's name gives the rename up.
- macOS: double-clicking a GCarve project in Finder, or dropping one on the Dock icon, opens it. macOS used to answer "GCarve cannot open files in the GCarve Project format".
- Help › Report a Bug and the "Sorry, it stopped last time" report work without signing in, and the email address is optional. Signed-out reports were refused with "reload the page and try again".
- Big drawings no longer run GCarve out of memory. Every undo step used to keep a full copy of the drawing (up to 100 of them), so a large import with a few dozen edits could fill the web app's memory and stop it. Undo history now keeps at most 300 MB: very large drawings get fewer undo steps, and always at least the last one.
- Saving a large drawing uses far less memory, and so does the recovery copy GCarve keeps of unsaved work. Saved files are exactly the same as before.
- Light look: the tooltips over the tools are readable again. They showed as black boxes (dark words on the dark box).

## 0.1.67 (2026-12-14)

New
- The Text tool's Font list now has an "On this computer" section: every font installed on your computer (on Windows the Fonts folder and your own fonts folder, on a Mac and Linux the system and user font folders), besides GCarve's own fonts.
- Command line: gcarve fonts lists those fonts (--json too).

Fixes
- Fonts are listed by their English names, so a family like Verdana opens its regular face instead of its bold one.
- Parasolid (.x_t) and other 3D CAD files now get a hint on how to export them in a format GCarve reads, instead of a plain "can't open".

## 0.1.66 (2026-12-14)

New
- Command line: the gcarve program now also works without its window, for scripts and batch jobs. gcarve info, check, export (G-code with the project's post or --post; refuses when the safety check finds something unless --anyway), convert (any file GCarve reads to SVG, DXF, DWG or a .tlp project), posts, and mcp (connects an AI assistant to the open window). Every command takes --json and --help. On a Mac it is GCarve.app/Contents/MacOS/gcarve. Help › How Do I…? has the details.

Fixes
- A font file (.ttf, .otf) opened with File › Open or dropped on the window is now added as a font, the same as Add a font file… in the Text tool, instead of "GCarve can't open .ttf files".

## 0.1.65 (2026-12-14)

Fixes
- Windows: on some older PCs the graphics driver froze or closed GCarve before its window appeared, with no message at all. GCarve now notices a start that never showed its window, and from the next start on it uses the software renderer it brings along, so it opens on those PCs.

## 0.1.64 (2026-12-13)

New
- Profile, Pocket and Drill toolpaths have a Bottom button next to Cut depth: the depth becomes the board's thickness and follows the board when its thickness changes.
- Machines: Sienci AltMill ATC (2x4, 4x4, 4x8) and Onefinity Elite with the Easy ATC by RapidChange (Gen 2 Redline and Gen 1 Masso, every size). They write one G-code file with a tool change before each bit.

Fixes
- V-carving: on curved outlines the V-bit no longer makes a short trip out to the edge and back at nearly every point of the curve. Walls come out smoother and jobs are shorter (a third less V-bit cutting on a sign with scrollwork).
- V-carving with a flat depth and a clearing end mill: the V-bit no longer runs through floor the end mill already cleared.

## 0.1.63 (2026-12-12)

New
- Windows 10 / 11: on a PC without working OpenGL 2 (no graphics driver, Remote Desktop, a virtual machine), GCarve now starts again by itself on a built-in software renderer (Mesa) instead of stopping with a message. It draws more slowly but everything works. The x64 zip and the installer carry it in a software folder.

Fixes
- Carbide Create: files with labels that are not valid UTF-8 text now open, and a damaged file says where it is damaged or that it was cut off.

## 0.1.62 (2026-12-12)

Fixes
- V-carving a big or very detailed drawing could stop GCarve. It now carves it.
- A 3D model whose file makes it more than ten times bigger than the board is now fitted into half the board (the status line says so). At its true size it could make GCarve run out of memory.
- Dashed lines (3D model frames, rapids, guides) are drawn only where they show on screen, so zooming far in no longer slows GCarve down or stops it.
- Carbide Create: a file GCarve can't read now says what it looks like, and files that start with a byte-order mark open.

## 0.1.61 (2026-12-10)

New
- Keyboard shortcuts can be changed: Edit › Change Keyboard Shortcuts… lists every command and tool. Click a row and press the keys you want; a key already in use can be taken over. "Reset" puts one key back, "Reset all to defaults" puts them all back. Menus and tooltips show your keys.
- Windows installer: GCarve-0.1.61-Windows-setup.exe is one file for Windows 7 to 11. It needs no administrator rights, adds GCarve to the Start menu (and the desktop if you like), opens .tlp files in GCarve and can be removed under Installed apps. The zip files stay for those who prefer them.

Changed
- "Install update" now puts the new version in place of the running one and restarts GCarve (updates after this release). If that does not work it opens the downloaded file as before.

## 0.1.60 (2026-12-10)

Fixes
- Windows: when GCarve cannot open its window, it now says so and why, instead of doing nothing after you start it. The usual cause is a missing or too-old graphics driver (GCarve needs OpenGL 2): update the driver, or use GCarve in the browser at gcarve.app/app.
- Windows: if the program stops on an error, a message says so; the next start offers to send a report.

New
- Vietnamese (Tiếng Việt): Preferences › Language.

Changed
- GCarve's downloads and source moved to github.com/gworkshopapps/gcarve. Installed copies find updates at the old address too.

## 0.1.59 (2026-12-10)

Fixes
- Windows 7 / 8 downloads (64-bit and 32-bit) could stop right at start on some PCs. They are built differently now. If GCarve never opened for you from one of those two files, download it again.
- The Cut Plan label said "in in" for inches.

New
- Cut Plan: a part's line can go on with "grain" (its length follows the sheet's grain) and the edges to band (L for each long edge, W for each short one, or all); the total length of edge banding shows with the shopping list. "For a table saw" lays the parts out with straight cuts right across only. "Print the list…" opens a page with what to buy, the parts, a picture of every sheet and, for a table saw, the cuts in order.
- Rotary turning: "Left for a finishing pass". The passes down rough faster and stay that far off the shape, then one fine pass cleans it.
- The drawing tools at the left can be dragged into another order. View › Reset Layout puts them back.
- PDF files: live text comes in as editable text, at its place, size and angle, set in GCarve's font (the file's own fonts are not read).
- DXF files that hold only filled areas: fills with ellipse or spline edges come in too.
- 316 Woodpeckers (Ultra-Shear) router bits in the bit catalog.
- The top bar has an account button (Sign in, or your initial once signed in) and shows "Update GCarve" when a newer version is out. The update box says "Install update", then "Restart to use it."
- AI assistants (Help › AI Assistants…) can make a cut plan and set a profile's offset from the line.

Changed
- Every part of the app is translated again in all 11 languages (184 newer texts were English only).
- The Mac download opens in a tidier installer window.

## 0.1.58 (2026-12-08)

Fixes
- The side panel keeps its width. With a vector selected, the Properties tab could be wider than the panel, and the panel then grew a little with every movement of the pointer until it covered the drawing. What the panel shows is now fitted to the panel, and its widest row wraps. Drag the panel's edge to make it wider or narrower.

Changed
- Signed-in Pro members and founders no longer see the Donate button, the Help menu's Donate item or the Donate setting.

## 0.1.57 (2026-12-08)

Changed
- The tool rail at the left shows icons only, packed close: it takes about half the width it did (one column or two), so the drawing gets more room. The icons keep their size. A tool's name shows when the pointer rests on it.
- To get the names back under the icons: Preferences › Show names under the tools, or View › Names Under the Tools.

## 0.1.56 (2026-12-08)

New
- A DXF or DWG file that holds a 3D model instead of a drawing (3D faces, as some 3D programs save) comes in as a 3D model, like an STL. It used to answer "Nothing to import".

Fixes
- SVG files that came in empty now open: files whose tags are written with a prefix (svg:path, svg:g), and SVG or DXF files saved as UTF-16 text.
- An SVG whose shapes are all hidden (a layer switched off in the drawing program) or only inside definitions (a clip path, an unused symbol) brings them in and says so, instead of "Nothing to import". A hidden layer next to visible ones still stays out.

## 0.1.55 (2026-12-07)

Changed
- Feeds, RPM and pass depth typed for a bit in the Tool Library are what the bit cuts at. With automatic feeds on they used to be replaced by GCarve's suggestion until a preset was saved for the board's material. A bit nobody typed feeds for still gets the suggestion. Typed feeds far outside what the bit can take show a warning. Bits edited before this version: type the number again once.
- A pass depth is cut as typed down to 0.0005 in (0.013 mm). Anything under 0.005 in used to be raised to 0.005 in without a word; thinner than 0.0005 in is raised and says so.
- Tabs taller than the cut is deep can't be made: the toolpath now says there are none instead of leaving them out silently.

Fixes
- A Profile cut along an open line with a ramp entry reaches full depth from end to end: the bit now runs back along the line at full depth. Before, the stretch of the last ramp stayed too shallow, and a single ramped pass left most of a short line shallow.
- A line in a Profile toolpath with an onion skin is cut to full depth (there is no part for the skin to hold). It stopped a skin short.
- A separate last pass on a cut on the line (or an open line) has no side to leave stock on: the toolpath now says it is left out instead of dropping it silently.
- The feeds line under the bit in a toolpath form shows the pass depth typed in that toolpath, and judges the feeds by it. It showed the bit's suggested pass depth whatever was typed.
- Two Trees TTC450 Ultra: the 500 W spindle is listed at 8,000 to 12,000 RPM. It said 30,000, the top of the range on the maker's page, which the 500 W spindle does not reach. Choose the machine again to get the new numbers in a drawing made before.
- AI assistants (MCP): "check" now reports a bit set faster or slower than the spindle turns, and a bit's holder near a clamp. It looked the bits up by toolpath number, so most of these were missed.

## 0.1.54 (2026-12-07)

New
- Profile toolpaths have "Offset from the line" (More options): the whole cut is moved off where it would run. Inside and outside cuts: a positive size leaves that much on the part, a negative one cuts that much into it. On-the-line cuts: positive is outside the shape, negative inside. Closed shapes only. Handy after a round-over bit: cut the part out a hair off its line and no step shows where the two bits meet.

## 0.1.53 (2026-12-06)

Fixes
- A 3D model (STL, OBJ, 3MF, STEP) comes in at the size in its file, depth included. It used to be fitted to half the board and 1/4 in deep whatever the file said. STL and OBJ files don't say their units: GCarve reads them as millimetres unless that makes the part tiny, and "The file is in" (3D Models) switches between mm, inches and cm. "True size" goes back to the file's size.
- Turning, tilting or laying a model flat keeps its scale: width, height and depth follow the new pose. With Keep proportions a new width or height scales the depth too.
- The preview of a 3D toolpath no longer paints the model as a solid block: its rows are drawn faint, in the drawing and in Simulate (2D and 3D), so the model, the carved board and the tabs of a cut-out stay visible.
- "Cut it out with tabs" opens the cut-out's form with tab editing on: the tabs show as squares on the drawing; drag one along the outline, click the outline to add one, click a tab to remove it. The evenly spaced tabs of any Profile now show whenever its form is open.
- Keep proportions in 3D Models works: a new width or height scales the other sizes. The boxes show rounded numbers, and those were taken for edits, so nothing followed.
- A long thin 3D model no longer stops the app on graphics cards limited to 2048-pixel textures (its preview picture was too wide).
- The view goes to a small 3D model when it is imported (a 9 in part on a 60 x 96 in board was a speck), Zoom to fit counts 3D models, and the 3D simulation frames a job that is far smaller than the board.
- When a cut-out's form opens for its tabs, the view moves so the whole part stays in sight beside the form. The tab squares go away when the form closes.
- The 3D button under the drawing works in Simulate too (it turns the carved board); it did nothing there.

## 0.1.52 (2026-12-06)

New
- Click a 3D model on the drawing to pick it: Properties shows its size and depth, Cut the part free, and buttons for its settings, a 3D toolpath, Cut it out with tabs and View in 3D. Double-click it to open its settings.
- A 3D view while designing: press 3D under the drawing (or View › 3D View of the Models) to turn the board and the models as they will be carved.
- 3D Models: Tilt turns a model any angle about X, Y and Z, and "Lay flat on its biggest face" puts its largest flat face down on the board.
- "Cut it out with tabs": outlines the models and adds a through Profile with 4 tabs in one step. Profile, Pocket and the other toolpaths offer "Use the 3D model's outline" when a drawing has only a 3D model.
- 3D toolpaths: Finish with Rows, Rows both ways (X then Y) or Laps following the outline (a 3D contour), and an Area choice: the model's box, only where the model stands, or the whole board (or inside selected vectors).

Fixes
- The toolpath buttons were greyed out on a drawing with only a 3D model in it.

## 0.1.51 (2026-12-06)

New
- Job Setup › Work offset: pick G54 to G59 and every exported file uses that stored zero (the post's G54 becomes it, or it goes in before the first move).
- Machine list: a generic 3020 engraver (3020Z-D52 and similar, Mach3, 300 x 200 mm). Check your travel and spindle: sellers' figures differ.

Fixes
- Post-Processors: the Export button next to a post did nothing (the row under it took the click). Buttons inside list rows work again everywhere.
- Deleting the last toolpath in a folder no longer makes the folder disappear.
- The Export G-code dialog remembers the Setup sheet and the one .zip boxes. Tile still starts off each time, since it changes the cuts.

## 0.1.50 (2026-12-06)

New
- 3D Models › "Cut the part free": the board round a 3D model is cleared down to the model's lowest point, so the bit reaches sides that taper all the way to the bottom. Cut it out with Outline as vectors and a Profile with tabs.
- 3D Models › "Side facing up" and Turn 90°: choose which side of a model faces up and turn it on the board (models imported in this session).

Fixes
- Editing a bit in the Tool Library no longer reworks the toolpaths on every key: the change goes in once typing pauses.
- STEP models are imported with finer facets.

## 0.1.49 (2026-12-05)

Fixes (safety)
- A pocket or profile cut in several passes could cut part of the shape at full depth before the pass above it, when GCarve reordered the cuts for shorter travel (seen on a two-shape pocket). Every pass is now cut before the pass below it over the same ground.
- With posts whose start doesn't lift Z (Estlcam, GRBL, Mach and others), a file's first move went sideways at whatever height the bit was. Files now lift Z to the safe height first.

## 0.1.48 (2026-12-03)

Fixes
- A size typed into Properties (X, Y, W, H or a circle's Diameter) is applied when you leave the box: Tab, a click elsewhere, or Done on a touch keyboard. It was applied on Enter only and otherwise fell back to the old value. Esc still gives the typed text up.

## 0.1.47 (2026-12-03)

New
- With one circle selected, Properties shows a Diameter box under X / Y / W / H. Type the new size and press Enter: the circle resizes and stays round, whatever "Keep proportions" is set to.

## 0.1.46 (2026-12-03)

New
- The side panel's tabs (Properties, Layers, Toolpaths) can be dragged sideways into another order. The order is remembered on this computer.
- View › Reset Layout puts the tabs back in their stock order, shows the side panel and the tool rail again and unfolds every list.

## 0.1.45 (2026-12-03)

Fixes
- A profile toolpath cuts holes and cutouts before the outline around them, also for a part nested inside a cutout. The cuts were ordered only for the shortest travel, so an outline could be cut first and free the part with work left inside it. "Keep order" still cuts in the drawn order, and separate toolpaths still cut in list order.

## 0.1.44 (2026-12-03)

New
- G-code style "GRBL, one file with tool changes (gSender)", inch and mm: a job with several bits is written as one file. Before every bit, the first too, the spindle stops, the bit lifts and an `M6` follows, so gSender (tool-change wizard or fixed tool sensor) or Carbide Motion (BitSetter) pauses there and measures the new bit. The file ends once, with the spindle off. The plain GRBL styles still write one file per bit: GRBL itself refuses `M6`.
- The gSender controller on Shapeoko machines now picks this style.

## 0.1.43 (2026-12-03)

New
- Layers can be put in order: drag a layer by the dots on its left. Right-click a layer for more: rename, duplicate, select its vectors, move the selection to it, move up / down / to top / to bottom, show only this layer, lock the other layers, merge into the layer above, delete keeping or with its vectors.
- Cut Plan: File › New from a Wizard › New Cut Plan… takes a parts list (name, length, width, how many) and the sheet sizes you have or can buy, with prices if you like. It lays the parts out over the cheapest mix of sheets, using what you have first, and shows what to buy, the cost and the waste. The space between parts and the border at the sheet edge are kept exactly; "Keep the grain" runs every part's length along its sheet's long side. OK opens a project with one sheet per board, the parts named, and a cut-out toolpath with tabs.
- Shapeoko machines list gSender as a controller next to Carbide Motion (same G-code style).

Fixes
- A toolpath set to cut a whole layer keeps its vectors when that layer is deleted. It used to jump to another layer.

## 0.1.42 (2026-12-02)

New
- A light look: Preferences › Appearance offers Dark (as before), Light, or Match the system.
- Adding a bit takes three steps: Tool Library › Add a bit…, pick the kind, pick the size, then take a plain bit with suggested feeds or a maker's bit of exactly that size.
- The Export dialog shows the G-code style and lets you change it there. New drawings start with plain GRBL until you choose a machine.
- Toolpath dialogs show the cutting depths above the bit, Job Setup asks for units and size first, and several labels are plainer (Toolpaths, Selected, Cut width, Play).
- The command search also finds tools by the names VCarve uses.

Fixes
- Quitting while a save is still on its way to your account waits for it ("Saving… GCarve closes when it is done") and then closes. After a minute with no answer it closes anyway.
- Editing a toolpath and then starting a wizard that opens a new drawing could stop the app when OK was pressed. The toolpath form now closes when another drawing comes up.
- An SVG that holds only a picture says so, and suggests tracing it or drawing over it.
- Dropdowns show the hand pointer, and button text keeps the color it is painted with.

## 0.1.41 (2026-11-27)

Fixes
- A toolpath warning that every shape earns (for example "open shapes can't be v-carved") is listed once, not once per shape: 40 open lines no longer fill the side panel.
- Uploaded posts are read by what is in the file, not by its name: a Vectric post saved under another ending loads.
- Tool Library › Import reads a Fusion 360 .tools file directly (no unzipping first), and a file that is not a bit library says so in plain words.
- A 3MF from a slicer that holds only the printer's G-code says so, and asks for the model itself, instead of "no model in the 3MF file".

## 0.1.40 (2026-11-24)

New
- A G-code style for the Onefinity Redline (RealTime CNC) controller, in inch and mm: the units and plane are stated at the top (G17 G20 G90, or G21), the spindle starts with its speed on one line (M3 S…) before the first plunge, and the file ends with M5. Choosing an Onefinity with the Redline controller in Job Setup selects it.
- G-code styles for CNC-STEP KinetiC-NC, Felder Hammer (Eding CNC), Snapmaker, Two Trees ED1 and Techno LC Plus.
- 46 more machines in the machine list choose their G-code style by themselves.

Fixes
- A Vectric post (.pp) without "end" lines, which is how Vectric writes its own posts, was read wrong when uploaded: its move lines went into the file header once and the cuts used GCarve's defaults. **If you uploaded such a post, upload it again.**

These new styles were built from the makers' published posts and have not been run on those machines by us yet: run File › Export Air-Cut Test first and tell us how it goes.

## 0.1.39 (2026-11-23)

Fixes
- In a millimeter project the feed and plunge of a bit (Tool Library, and the feeds saved per material) are now typed and shown in mm/min. The fields were labeled mm/min but took the number as in/min, so 28 came out as F711 in the G-code. **If you set up bits in a mm project, open the Tool Library and check their feeds:** a number you typed as mm/min was saved 25.4 times too fast.
- The feed line under the bit in every toolpath dialog and the chip load on the feeds meter follow the project unit too (mm/min, mm/tooth).

Inch projects are unchanged.

## 0.1.38 (2026-11-23)

New
- Waterline 3D finishing: a 3D toolpath can go round the model in laps at constant height and cut only the steep sides that rows leave stepped (3D toolpath › Steep sides).
- STEP files (.step / .stp) from Fusion and other CAD programs open as 3D models, like STL. A part modeled standing up is laid flat.
- Suggest Toolpaths (Toolpaths menu): GCarve reads the drawing and proposes the cuts (holes, text, lines, inside shapes, cut-outs last with tabs). Untick what you don't want and add the rest.
- Turning on a rotary axis: a Pocket on a rotary job can turn the blank to a side profile you draw, with a preview of the part. Job Setup takes the lengths the chuck and the tailstock hold; toolpaths stay clear of them.
- Plasma cutting, first version: a Plasma torch tool (kerf, pierce height, pierce delay, cut height, cut speed), single-pass Profile cuts that pierce in the waste, and G-code styles for Langmuir FireControl, LinuxCNC QtPlasmaC, Mach3 / Mach4 and grblHAL. The torch is switched off before every move between cuts and at the end of every file. These files have not been run on a table by us yet: run Export Air-Cut Test first (it never fires the torch) and tell us how it goes.
- Toolpath previews are worked out in the background while you draw, so editing no longer waits for them.
- AI assistants (Help › AI Assistants) can ask for suggested toolpaths.

Fixes
- Tiled exports (long boards cut in sections) wrote curves as a few straight lines. Curves now stay true. If you tiled a job with circles or arcs in 0.1.37 or earlier, export it again.
- Binary STL files with padding or a wrong triangle count in their header open.

All of it is in the 12 languages.

## 0.1.37 (2026-11-22)

Privacy
- A short card at the first start says what GCarve sends to help improve it (which features are used, and problem reports without file names) and offers one switch: Preferences › Help improve GCarve. Switch it off and nothing is sent.
- Preferences has Delete my data (removes your usage and problem records from our server) and a link to the privacy policy.

Fixes
- Dimension tool: clicking an existing dimension with it no longer stops the app.

## 0.1.36 (2026-11-22)

3D carving
- Tapered ball nose bits: give the tip radius, the taper per side and the shank. 3D toolpaths, their stepover and the simulation use the real shape, so the cone never cuts into steep walls next to fine detail.
- Rest machining: a second 3D toolpath with a smaller bit can cut only where an earlier one couldn't reach (tick it in the 3D toolpath, under Boundary).
- Several 3D models combine into one carving: add, subtract, keep the higher or the lower, with lift, height slice and smoothing. One 3D toolpath can cut them all combined, and the outline of the result can be made into vectors.
- OBJ models can be imported, as well as STL and 3MF.

Toolpaths
- Drag knife: cuts in passes when the pass depth is shallower than the cut depth. The blade offset now starts at 0.25 mm, with a warning when it looks like the wrong units.
- A lead in / out keeps the start point picked with Make Start Point.
- Toolpaths that take a while are worked out one at a time behind a card that names each one, with a progress bar.

Working in the app
- In Polish, Dutch, Turkish and Korean too (12 languages), with every message translated.
- Tab into a number field selects its value, so typing replaces it.
- The toolpath panel wraps long hints instead of scrolling sideways.
- Help › User Manual opens the online manual (gcarve.app/docs/) in your language.
- Shorter dialogs: rows appear only when they apply.
- Files saved by Windows editors with a byte-order mark (bit libraries, posts, templates, drawings) open.
- macOS: the close button hides GCarve and keeps your tabs; Quit ends it.
- Preferences › Send problem reports (on by default): when something goes wrong, what the app said is sent to us without file names, and with your account if you are signed in, so we can help. Switch it off there.
- The Donate button can be hidden (right-click it, or Preferences).

## 0.1.35 (2026-11-14)

Post processors
- Upload posts… with many files at once adds them all to the list and keeps the board's post as it was, with one message saying how many came in (and how many couldn't be read). One file is still added and picked for the board.

GCarve Control
- A program line that writes the controller's memory (G10 L2 / L20 work zero, G28.1 / G30.1, `$` settings) is sent on its own, and nothing follows until the controller answers it: grbl stops listening while it writes, so lines sent then could arrive damaged.
- Checked end to end against a machine that counts down from home like stock grbl (FoxAlien Masuter 3S): an inch job homes, passes the start check and runs to the end.

## 0.1.34 (2026-11-13)

Variables
- Every box that takes a size also takes a variable, and now offers them as you type: start a name and a list of matching variables shows under the box with their values. Click one, or use ↓ / ↑ and Tab, and keep typing (`2*thickness + 1/8in`). Works in every dialog, toolpath depths, Job Setup, the size popups, the Properties panel, dimension lengths and Variables & Constraints.

Post processors
- Search by words in any order: maker, machine, controller, mm or inch, or the file ending (`shark inch`, `fanuc atc`, `.sbp`). Best matches first.
- Upload posts… takes many `.pp` / `.json` files at once, so a whole VCarve PostP folder comes in one go.
- Corrected against the makers' own posts: Roland writes machine steps (and a Modela post), MultiCam writes Z positive down with per-second feeds, WinPC-NC machines get their own post with per-second feeds, Next Wave waits for the spindle. New KOSY post. If you cut with one of these, do an air cut first.

Drawing
- Menus are no longer cut short on Windows, Linux and the web (File menu in 0.1.33).
- Refusals (locked shapes, dimension clicks on empty space) show a red banner.
- Locked shapes also refuse the Properties panel, Align, Distribute, Rotate, Nest and Distort.
- Nodes tool: drag a box to pick several nodes.
- Box Maker draws the box as you change the numbers. The Cabinet maker takes inside or outside sizes.
- Toolpaths and File menus grouped like the Vectors menu.

## 0.1.33 (2026-11-12)

Dimensions, variables and locks
- The Dimension tool ties to shapes: click a corner or a straight side (it highlights), then another. Two sides measure square across. A click on empty space is refused (Measure is the tool for loose points).
- The length box opens as soon as the dimension is placed. Type a size, a variable name, or `width = 12` to make a variable and tie the dimension to it. Change the variable later and every dimension tied to it follows.
- Setting a length between sides moves the whole side, so shapes keep their angles. "Stays still" picks which end stays.
- Lock a corner or a side in place: right-click it. A padlock shows; it can't be dragged, the shape can't be moved, and dimensions move their other end. A dimension with both ends locked says so instead of moving anything.
- Fixed: with Snap off, the Dimension tool took clicks on empty space as if they were on a shape.

Drawing
- Nodes tool: Shift, Ctrl or Cmd-click picks several nodes; they move and are deleted together.
- Box Maker: sizes as outside or as the space inside the box; the other measure is shown.
- Array Copy, circular: the selection is placed on a radius for you, with buttons for the board center and the selection center, and an angle to fill. In every array layout, grouped vectors are copied as groups.
- Vectors menu: the everyday edits on top, the rest grouped under Create, Copy and Arrange, Clean Up, Distort and Sheets. Menus scroll when the window is too short for them, and greyed items say why.
- American spelling throughout the app.

Machines
- Post processors: Laguna by control (hand-held controller, iQ Pro / SmartShop M, Syntec, B&R, FANUC) and Techno Titan, written the way the maker's own post writes them. Laguna and Titan machines in the machine list pick them. The Techno Titan is no longer listed under WinCNC. New posts have not been run on those machines: do an air cut first.
- GCarve Control: an arc a GRBL controller would refuse is found when the file is loaded, with its line number.

## 0.1.32 (2026-11-12)

GCarve Control (GRBL, grblHAL, FluidNC machines)
- Positions from the controller are read in millimeters or inches, whichever it reports. With a controller reporting millimeters (the GRBL default) the position display and Follow the surface used wrong numbers. If you used Follow the surface in 0.1.30 or 0.1.31, probe again with this version.
- Machines without homing: Go to work zero and Resume lift in work coordinates and never move down; Park needs homing; the travel check is a warning instead of a block.
- Park picks the right corner on machines that count down from home.
- Touch plate and surface probing no longer leave the controller in relative mode after a failed probe, and take the height from where the probe touched.
- Stop holds first and resets once the machine stands still, so the position is kept.
- Start states inches and absolute mode first, so the job runs the way the preview shows it.
- Before Start, the file is checked for lines over 79 characters and for words GRBL refuses (G41, G42, G64); a warning for M7 and for files that name no unit.
- Resume from a line works inside a run of arcs; programs in relative mode are refused.
- Unlock after a limit alarm resets the controller. Short jobs no longer read "finished" while the machine is still starting. USB on Windows raises DTR for boards that need it.

Post processors
- ShopBot: speeds are written per second, as ShopBot expects. Earlier files asked for the feed per minute as if it were per second: re-export ShopBot files made with earlier versions.
- New: Komo (Fanuc with tool changer), FoxAlien, Two Trees, TinyG / g2core, Yeti SmartBench, Stepcraft, Probotix, MachMotion, myCNC, RosettaCNC, C.R. Onsrud (Fanuc), Mitsubishi, GSK / KND / HNC, DDCS, FlashCut, Estlcam controller; experimental: isel Remote and Heidenhain plain language. New posts are written from the makers' documentation: run an air cut first.
- Uploaded Vectric .pp posts: rate multipliers (per-second feeds) are honored; posts that scale coordinates into machine steps are refused with a message.

## 0.1.31 (2026-11-12)

- GCarve Control: Start Program no longer refuses a job on machines whose machine coordinates count down from home (stock GRBL after homing, for example FoxAlien). The travel check now takes both ways of counting.
- GCarve Control: Park goes to the back-left corner on those machines too.

## 0.1.30 (2026-11-12)

- Automatic dogbones: Profile and Pocket toolpaths have an "Inside corners" choice (As drawn / Dogbone / T-bone). Every inside corner is relieved for that toolpath's bit; the drawing is not changed.
- Cabinet maker (File › New Cabinet…): type a base or wall cabinet's outside size, shelves and how many. Every part is nested on sheets with its toolpaths: mirrored sides with dados, 5 mm shelf-pin holes and the toe-kick notch, bottom, top, shelves, toe kick, and the backs on a sheet of their own thickness.
- Joinery (Vectors › Joinery: Slots and Fit Test…): a fit test comb of slots from tight to loose, each marked with its fit, and slots sized to your board plus the fit you found.
- Cut report and part labels (File menu): the parts numbered per sheet, their sizes, how much of the board is used, the biggest offcut, and a label for every part.
- GCarve Control: Follow the surface. Probe a grid over the job's cuts and the program follows the board, so engraving and V-carving stay an even depth on a board that isn't flat.
- Arc tool: 3 points, center, or 2 points (a half circle).
- Tabs: with "One every", a least and a most per part; "First tab at the start point".
- Corners tool: a round too big for the corner takes the largest that fits.
- Windows and Linux: Preferences names Shift and Ctrl where it showed Mac key symbols.

## 0.1.29 (2026-11-12)

- Corners tool (C) in the tool rail: pick Dogbone, T-bone or Round and a radius, hover a corner to see the result in red, click to make it. Click a dogbone or round again to put the sharp corner back. A T-bone runs along the side you click nearer.
- Tabs: in a Profile toolpath, "Edit tabs on the drawing…" now sits next to "Add tabs". The evenly spaced tabs show as hollow squares; click an outline to add a tab, click a tab to delete it, drag one to move it.
- The toolpath form docks at the right side of the window instead of floating over the drawing.
- A tool options bar above the drawing shows the active tool's settings (polygon sides, star points, corner style and radius) and a line on how to use it.
- The tool rail can show two columns of tools (the » button at its top).
- Properties: X and Y are read and typed at the "Grows from" point, like VCarve's anchor.
- Fixed: the Design / Simulate buttons did nothing when the app was set to a language other than English.
- Preferences: background color for the drawing and the 3D view.
- Bit catalog: 42 bits from CIC Workshop (Cutting It Close) with their starting feeds.
- Pictures: 16-bit grey TIFF scans open.
- Linux: the menu entry made by install.sh shows the GCarve icon.

## 0.1.28 (2026-11-06)

- Fixed: some lettering made V-Carve toolpaths run out of memory and the app stopped (seen in the online app). Those drawings now carve normally.
- Post-processors: Syntec / Weihong, RichAuto, Next Wave and ShopBot end each file at the job's lift height instead of a fixed height (a fixed 1 in could lower a stopped bit into a thick board with Z zero on the table). A post can set its own with homeZ.

## 0.1.27 (2026-11-04)

- Fixed: on the desktop, Board / Job Setup squeezed its right-hand column (where you zero the machine, rotary, cut order, park position) to a sliver. Dialogs size to their content again; phones keep their sideways scroll.
- Job Setup › "Into the spoilboard": how far below the board a cut may go before Export warns about it (was always 1/16 in).
- Post-processors: {XH} {YH} now follow Job Setup's "Park the bit at X / Y" (Vectric .pp posts that use the home position get it).

## 0.1.26 (2026-11-04)

- Post-processors: the lift height at the end of a file ({SAFEZ}) now follows Job Setup's "Lift for moves" instead of a fixed 0.8 in. A post can also set its own lift (`safeZ`) and home position (`homeX`, `homeY`, `homeZ`).
- New post placeholders: {XH} {YH} {ZH} (home) and {XLENGTH} {YLENGTH} {ZLENGTH} (board size). Vectric .pp posts that use these now get real numbers.
- Help › How Do I…? has a new topic: change a post-processor for your machine, or write your own.
- Phone-size screens: check boxes, the community dialogs and the How Do I…? list wrap their text instead of running off the edge.

## 0.1.25 (2026-11-03)

- Mac: the menus (File, Edit, Vectors, Variables, Toolpaths, View, Help) are now in the menu bar at the top of the screen, with the usual GCarve menu (About, Settings, Hide, Quit). The command search moved up next to Export G-code. Keyboard shortcuts work as before.
- Windows, Linux and the online app keep their menus in the window.

## 0.1.24 (2026-11-03)

- Fixed: on macOS 26, closing the window with the red close button could make GCarve "quit unexpectedly".
- Phones and narrow windows: dialogs now fit the screen (wider ones scroll sideways), and OK / Cancel always stay in view.
- A new Profile toolpath now starts with tabs on, so a first cut-out doesn't throw its part.
- Small parts get as many tabs as fit instead of none; tiny holes are cut without tabs and without a warning.
- Whole jobs are now tested automatically before each release, the way a person does them: every New… wizard, drawing and cutting shapes and text, opening files from other programs, Undo / Redo, and saving and opening a project again.

## 0.1.23 (2026-11-03)

- Every menu command, field, checkbox, drop-down and button is now tested automatically before each release, the way a person uses the app. These fixes came out of it:
- Fixed: on a Mac with no SpaceMouse plugged in, View › Connect a SpaceMouse… closed the app.
- Fixed: the command search (⌘K) could close the app while VoiceOver or another accessibility tool was on.
- Fixed: on older graphics cards, a tall or long, narrow board could close the app when showing the toolpath preview or the simulation.
- Fixed: the shop name (Preferences) and the bit name pattern (Tool Library) didn't take typing when settings couldn't be saved, as in a private browser window.
- Buttons, checkboxes, switches and tabs now have names for screen readers.

## 0.1.22 (2026-11-03)

- **Fixed: the X / Y / W / H fields in Properties took no typing.** They looked editable, but anything typed was replaced at once. Type a position or size and press Enter: the selection moves or resizes again.
- Fixed a crash in adaptive clearing on a large pocket with a big bit.
- G-code saved as a .txt file opens like a .tap or .nc file; TIFF pictures open for tracing and for drawing over.
- AI assistants (Help › AI Assistants…) can now put vectors on layers, hide layers and mark a layer as a keep-out area for clamps.
- Fewer ways for unusual files and settings to stop the app (empty bit list, odd sizes in LightBurn files).

## 0.1.21 (2026-11-02)

- **Let an AI assistant work in GCarve** (Help › AI Assistants…): any assistant that speaks MCP (ChatGPT desktop, Cursor, VS Code / Copilot, LM Studio and others) can draw, add text, set the board and machine, add and edit toolpaths, check times and feeds, preview the carved result and export G-code in the open drawing, while you watch. Off until you switch it on; it only answers on this computer, and every change is one undo step.
- **Picture to Draw Over** (View menu): place a photo or sketch under the drawing to trace over, saved with the project. Move it by dragging while Picture Settings is open; size and fade it there.
- Deleting a sheet keeps toolpaths that were set to a later sheet pointing at the right one.
- Fixes: toolpath names with several words read back right in the cut-order warning; feed presets saved in English apply to boards named in another language; more messages translated.

## 0.1.20 (2026-10-29)

- **Right feeds in every language**: the default board material was saved under its translated name ("Sperrholz", "合板"…) and got hardwood feeds instead of plywood feeds. Material names in all seven languages are now recognised, and the material list is translated.
- **Warnings and safety checks in your language**: toolpath warnings and the export safety check now show in Spanish, German, French, Italian, Portuguese, Japanese and Chinese.
- **Help › How Do I…? fully translated**, with menu names that match the real menus.
- **Sheet names** ("Sheet 1", "Back of …") and the starter projects follow your language.

## 0.1.19 (2026-10-28)

- **More of GCarve in your language**: messages in the status bar, the results of the wizards and makers, and error messages now show in Spanish, German, French, Italian, Portuguese, Japanese and Chinese too (Preferences › Language).
- **Komo Fusion XL 624** in the machine list: the extended 6 × 24 ft table.

## 0.1.18 (2026-10-28)

- **Stencil Bridges** (Vectors › Stencil Bridges…): letters cut right through the board keep their middles. The inside of an O, A, R or B gets a bridge to the rest of the board, up and down or across, as wide as you choose. Use it for stencils and cut-out signs.
- **A new install window on the Mac**: the disk image opens on a branded window that shows you where to drag GCarve.
- **Japanese and Chinese in the online app**: the online app downloads a font for them, and the translated pages of gcarve.app open the app in their language.
- **Sturdier file import**: damaged or oversized ZIP, PDF, Carbide Create, DWG and 3MF files are refused cleanly instead of using up memory.

## 0.1.17 (2026-10-27)

- **GCarve speaks seven more languages**: Spanish, German, French, Italian, Brazilian Portuguese, Japanese and Simplified Chinese. Preferences › Language switches the menus, tools, dialogs and tips at once (Japanese and Chinese use your system's fonts; the online app downloads one). Messages that report numbers are still in English for now.
- **Spoilboard Maker** (File › New Spoilboard…): a board the size of your machine's table with a centred grid of holes for threaded inserts, an optional surfacing pass and engraved grid lines.
- **Batch of name signs** (File › New Sign…, "One sign per line"): every name gets its own sign with the letters sized to fit, laid out over as many sheets as it takes.
- **Clock Maker** (File › New Clock…): numerals or Roman numerals round a dial, hour and minute marks, the movement hole and the cut-out.
- **Tray Maker** (File › New Tray or Cutting Board…) with bowl bits (a ball nose with a corner radius), hand holds and a juice groove; **Cabinet Door Maker** (File › New Cabinet Doors…) from a cut list, nested over sheets.
- **Inlay Wizard** (Toolpaths › Inlay Wizard…): V-bit or flat inlay with the plug mirrored on its own sheet.
- **Carbide Create .c2d projects open** (v6 and v7), with their vectors, text and toolpaths.
- **Halftone from Picture**, **Living Hinge** and **Onion skin** on profiles (parts held by a thin skin, cut free in one last lap).
- **Fonts**: a zipped font download (Google Fonts) can be added as it is; web fonts get a clear message.
- **Fixes**: the signed-out web app no longer logs an empty cloud error; many smaller fixes.

## 0.1.16 (2026-10-26)

- **The Mac app is signed and notarized by Apple**: it opens with a double-click, no "unidentified developer" warning.
- **New Sign** (File › New Sign…): type the words, the board size, a shape and a font; a ready job opens with V-carved letters sized to fit, a V-groove border and a cut-out with tabs.
- **Box Maker** (Vectors › Box Maker…): a finger-jointed box (with or without a lid) as flat panels, with fit play and dogbone corners for your bit.
- **Adaptive clearing** for pockets: the bit's sideways load stays steady everywhere (helix entry, laps along the cut edge), with an optional chip-thinning feed boost.
- **Relief from a picture**: a photo or logo's brightness becomes carved height, or a lithophane.
- **Surface the Board**, **countersinks** on drills with a V-bit, and **job cost** from a board price and your shop rate (setup sheet and toolpath list).
- **Safety**: warnings when a cut is deeper than the bit sticks out of the holder, and when a wide holder would reach a clamp (keep-out layers now have their own clamp height).
- **Getting started**: a five-step checklist for new users and ready starter projects on the start card.
- **GCarve Control**: tool-change pauses, outline the job, rapid and spindle overrides, spoilboard surfacing.
- **More**: one-click problem reports after an error or a crash, zip archives are refused with a clear message (unpack them first), and many smaller fixes.

## 0.1.15 (2026-10-23)

- **Rotary jobs**: Job Setup › Rotary (A axis, along X or Y) with the blank diameter; the board is the unrolled surface and every G-code post writes the turn as A. Rounding toolpath for a square blank, Vectors › Rotary Layout for wrapped spirals and flutes, and the 3D view shows the carved cylinder.
- **New toolpath options**: Moulding (sweep a profile along rails, with an optional clearing bit), keyhole slots, drag knife, sketch carving (from a picture or a 3D model), follow a 3D model, merged toolpaths (one tour per bit), cut in drawing order, cutter compensation (G41/G42 for posts that know it), park position at the end, and a ghost-run twin of every file (spindle off, above the board).
- **Two-sided jobs**: the back sheet shows the front mirrored, its simulation starts with the front's cuts, and nesting moves both sides together.
- **Cabinet work**: import a CSV cut list (labelled parts nested onto sheets), shelf-pin hole rows, Plate Production from a list.
- **Drawing**: Freehand tool, Distort (bend along a curve, fit between two curves, fit into four corners), Vector Selector, Fit Arcs and Curves, Vector Texture, angular / horizontal / vertical dimensions, arched text, line spacing, kerning by hand, a "Grows from" anchor for sizes.
- **Nesting**: from any corner, mirrored parts, inside an offcut, fill the rest with the smallest part.
- **Pictures**: trace one colour or one area, brightness / contrast / gamma for Photo V-Carve, WebP pictures.
- **Bits**: folders in the Tool Library, bit names from a pattern, custom form cutters drawn as a vector.
- **More**: job templates (.tlpt), PDF vector export, Save Preview Image, lithophane view, wood colours by board material, shop name and logo on the setup sheet, Gerber aperture macros, LightBurn pictures, File › Send to GBurn (laser).

## 0.1.14 (2026-10-21)

- **Set up your own mouse** (Edit › Preferences… › Mouse): start from the Fusion 360, Blender, VCarve / Aspire or SketchUp style, then choose what a left, middle or right drag does on its own, with Shift and with Ctrl / ⌘ (orbit, pan or zoom), what a trackpad swipe does, the zoom and orbit speeds and the wheel direction. The 3D view uses all of it; the drawing's middle and right buttons and wheel follow it too.
- The 3D view's Mouse menu has a shortcut to these settings.

## 0.1.13 (2026-10-21)

- **Hidden layers hide their toolpaths**: when you hide a layer, toolpaths that cut only vectors on that layer (or are set to a hidden layer) disappear from the drawing too. Export still writes every toolpath.
- **HPGL plot files**: open or import .plt / .hpgl files (CorelDRAW, sign cutters, laser shops); each pen comes in as its own layer.
- **One account for every G Workshop app**: signing in, your dashboard and settings now live at gworkshop.app, with one free account for GCarve, GBurn, GSketch and Phosphor. Community projects moved to gworkshop.app/projects (old links still work).

## 0.1.12 (2026-10-20)

- **Paths, Picked, All on the bottom bar**: choose which toolpaths the drawing shows while you edit. Paths off draws and works out nothing; Picked shows only the toolpath you click; All shows every one. Simulate still cuts them all.
- **3D view**: the carved surface now reaches the edges, so cut-outs near the board edge no longer show a false lower ledge.
- **Polyline / curve drawing**: Delete or Backspace takes back the last point you clicked.

## 0.1.11 (2026-10-20)

- **Share to Community, better pictures**: pick which picture is the cover (the simulated cut or a photo of the real thing); a photo you add becomes the cover unless you choose otherwise. Up to 4 pictures.
- **Your name, or not**: show your name on a shared project, with a page listing all your projects on gcarve.app/projects, or stay "A GCarve maker". Your email is never shown. You can change it later on the project's page.

## 0.1.10 (2026-10-20)

- **Projects made on other setups fit yours**: when you open a project saved for another machine, post-processor or bits than yours, GCarve says what differs and offers to switch it: your machine and G-code style, your own bits of the same size, and your board's thickness (through cuts follow it). Any time: File › Make It on My Machine….
- **Free community projects**: File › Free Community Projects… opens gcarve.app/projects. Download a project (.tlp), open it, and fit it to your machine as above.
- **Share to Community**: File › Share to Community… puts your project on gcarve.app/projects for others to cut on their own machines: a title, a few words, tags, a license, a picture of the simulated cut and your own photos. It is checked before it appears.

## 0.1.9 (2026-10-20)

- **More files open**: EPS (Illustrator, Affinity and other PostScript), LightBurn projects (.lbrn2) with their layers, and 3MF 3D models (Bambu and other multi-part files too) for 3D carving.
- **Quicker editing**: while drawing, only the toolpath you click in the list (or the one open in its dialog) is shown and worked out, a moment after you stop editing. Simulate and Export always work out every toolpath. Want them all while drawing? View › Every Toolpath While Drawing.

## 0.1.8 (2026-10-19)

- **Phone-sized layout**: on a narrow screen the menus fold under one ☰ Menu, panels start folded, and one finger pans the drawing (two fingers pan and pinch to zoom).
- **Tabs**: "One every" a set distance gives bigger parts more tabs, or keep the same number on every part. Placed tabs can be dragged along the outline.
- **Sheet names**: double-click a sheet tab (or right-click › Rename) to name it; VCarve sheet names come along. The sheet tabs scroll sideways when they don't fit.
- **Job setup in plain words**: "Lift for moves", "Where you zero the machine", "Touch off on top of the board", with an "At the machine" summary of what to do before you cut.
- **Photo of the board**: View › Photo of the Board…: pick a photo of the board on the machine, click its four corners, and it's straightened under the drawing so you can place parts around knots and old cuts.

## 0.1.7 (2026-10-19)

- **All sheets on one screen**: the All sheets button by the sheet tabs (or View › All Sheets Side by Side) shows every sheet in a grid. Click a sheet to work on it; drag vectors onto another sheet to move them there, toolpaths and all.
- **Toolpath list**: folders (drag toolpaths in, or ⌘ / Shift-click several and Group…), each with an eye and its own Export; view by folders, by sheet or by bit; show all toolpaths or only this sheet's, and filter by layer. Each toolpath shows the sheets it cuts on and is greyed when it cuts nothing on the sheet you're on.
- **Where a toolpath cuts**: Applies to picked vectors, a layer, a group or all vectors, on all sheets or one sheet only. Right-click a toolpath to cut it on all sheets, on this sheet only, or its layer on every sheet.
- **Tabs**: evenly spaced tabs can keep off corners (on for new toolpaths), and a clearer Place tabs on the drawing button.
- **3D view**: zoom in and hold still to see the part on screen at full detail; a lighter view while the cut plays.
- **Top bar**: the command search sits at the right of the menus, and Design / Simulate is centred.

## 0.1.6 (2026-10-19)

- **3D view**: the carved board is drawn more accurately. Cuts are no longer widened and thin strips between cuts no longer disappear, with more detail overall.
- **Mouse wheel in 3D**: a spin of the wheel now only zooms (it could zoom and orbit by turns on mice with smooth scrolling); two-finger trackpad swipes still orbit or pan.
- **VCarve projects (.crv)**: tabs placed by hand in VCarve land in the same places.

## 0.1.5 (2026-10-19)

- **VCarve projects (.crv) open with their toolpaths**: profile, pocket, drill, V-carve and chamfer toolpaths come across with their bits (feeds, speeds, V angle), depths, tabs and ramps. Toolpath folders and merged toolpaths become groups in the toolpath list.
- **Text from VCarve** comes in as letter outlines, grouped per text (text on a curve can sit up to about 1/32 in from VCarve's position).
- **Array copies**: any toolpath can now be repeated across a grid (rows × columns, with a spacing), like VCarve's Array Copy Toolpath. VCarve array copies open as this.
- **Simulation**: playback speed slider (1× to 200×), and a Show menu: all moves, only what has been cut so far (the tool's trail) or none, plus rapid moves and the cutter on or off, in 2D and 3D. The status bar's Paths switch now also hides the lines in the 3D view.
- **Opening files**: the Open screen leads with "Open a file from this computer", and big files show an "Opening…" card while they load.

## 0.1.4 (2026-10-19)

- **Open VCarve projects (.crv)**: File › Open (or drop the file on the window) brings in every vector with its layer, and each VCarve sheet with its board size and thickness. The .crv file is never changed. Toolpaths aren't read yet: add them in GCarve.
- Fixed a stray line drawn across the screen by tiny shapes that double back on themselves.
- Security update of the encryption library used for sign-in and update checks (rustls 0.23.46).

## 0.1.3 (2026-10-18)

- **Update now** (Help › Check for Updates): downloads the new version for your computer and opens it, with the steps to install it. If the download doesn't work, the download page opens in your browser instead.
- Fixed a crash when the toolpaths or a 3D model are one long, very thin strip (a texture too tall for the graphics card).
- Esc closes the Start a job card.

## 0.1.2 (2026-10-17)

**What's fixed in 0.1.2**
- Links open again: Donate, Download, Support, the website and **sign in through the browser** did nothing in 0.1.1 (the browser-opening feature was left out of the build).
- The Dock (macOS) and taskbar show the GCarve icon instead of a generic one.
- Help › Check for Updates: a dev switch and a live test behind it; 0.1.1 users get the update notice.
- The ⌘K command palette takes the first letter typed right after opening.
- About GCarve counts the built-in post-processors instead of a stale number.

## 0.1.1 (2026-10-16)

- Help menu: **Report a Bug**, **Request a Change**, **Check for Updates** and **Donate**, all inside the app.
- The app now tells you at start when a newer version is out (Help › Check for Updates).
- A clearer sign-in box: one button for sign-in or sign-up (email link, passkey or password), password fields as a shortcut.
- Reports sent while signed out now go through.

## 0.1.0 (2026-10-16)

First public desktop build of the Rust version of GCarve.

**Highlights**
- Design, toolpaths, 3D simulation and G-code export: profile, pocket, V-carve, inlay, drill, bore, thread, chamfer, prism, flute, texture, photo V-carve, 3D relief.
- Open VCarve / Fusion / any G-code (.tap .nc .gcode .ngc .cnc): the bit is recognised, the program is simulated, checked and can be re-posted.
- Import DXF, DWG, SVG, PDF, Illustrator, STL and pictures to trace. Export SVG, DXF, DWG.
- SpaceMouse (3Dconnexion) support in the 3D view and on the drawing.
- Much faster pocket, V-carve and cut-out generation on busy drawings.
- 66 post-processors, 29,000+ bits, 2,100+ machines.
- Crash recovery: unsaved work is offered back at the next start.
- Free to use with no account. Signing in is optional (File › Sign In…): it opens your browser, you approve the computer on gcarve.app, and cloud projects and shared libraries appear.

**Notes**
- macOS app is not notarized and Windows files are not code-signed yet (see the README for the first start).
- Checked here: macOS (Apple silicon + Intel), Linux x86-64 and ARM64 (headless), Windows 10/11 x64 and Windows 7 x64 (under Wine). The 32-bit Windows 7 build has not been run yet: please report how it goes.
