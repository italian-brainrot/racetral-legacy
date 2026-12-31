# Racetral

Racetral is a racing game and a modern reimagination of 1nsane (2000 video game), that is being developed by you (the AI) according to this document.

## Maps

- Like in 1nsane, the maps are finite, but endless to drive across because they wrap around seamlessly.
- The maps have terrain which the AI can pathfind through automatically based on the geometry and the surface material, as well as objects with more complicated meshes that AI is able to avoid crashing into, and they can have custom pathfinding in case they are track pieces.
- The terrain should support overhangs and caves.
- Automatic pathfinding should be able to consider jumps.
- Some maps might just be one giant object with custom pathfinding.
- Objects can have physics too.
- Some types of surfaces will be deformable, like mud.

## Vehicles

The focus will be on adding a huge variety of vehicles including a lot of unusual ones, for example dump truck, WW1 tank, dragster, a road roller, a robot walker, and so on. We will use simple, but realistic low poly models like in 1nsane, and we can have higher quality wheels and textures. All vehicles have a ragdoll driver and a 1st person camera.

## Physics

- Satisfying driving physics, closer to a simulator than 1nsane. A car should move and turn due to wheel spin, not from a force. Scripted forces should be minimized.
- Allowed "scripted" physics forces: wheel spin itself; pressing the key to flip the vehicle; forces from parts such as like propellers, jet engines, mechanical bearings; downforce.
- Like in 1nsane, the vehicles have soft body physics for deformation. There is no HP or engine damage.
- Wheels (or other modes of locomotion like tracks) should also have satisfying soft body physics to simulate tires.
- Wheels falling off should be rare and only triggered by extreme impacts.
- The physical shape of an object should match the visual shape well, including with deformations.

## Gameplay

There are several gamemodes:

- Race: First to finish the required laps wins. A lap is a set of checkpoints in predefined order.
- Jamboree: One checkpoint is active at a time. First to pass through it gets a point, and next checkpoint becomes active for everyone.
- Pathfinder: Many checkpoints are scattered on the map, first to drive through all checkpoints in any order wins.
- Domination: Checkpoints are scattered on the map. Go through a checkpoint to claim or steal it. Checkpoints earn points over time to whoever passed through them last.
- Capture the flag: One car spawns with a flag. Other cars can steal the flag by touching the runner. If you have the flag, you earn points over time, with bonus points for driving through active checkpoints while carrying it. The flag is heavy and slows the car down a little.
- Return the flag: A flag and a return zone spawn on the map. You get a point if you return it to the return zone, but the flag can be stolen. When a flag is returned, a new flag and a new return zone are spawned.
- Tag: Starts with one seeker. Seekers can touch hiders for them to become seeker too. Last hider wins.
- Destruction zone: a small zone spawns somewhere, often on top of a spot up somewhere high on the map. When you are in the zone, you gain points.
- Derby: If you can't move, you lose, last to be able to move wins.

There are 3 ways to recover from being damaged or flipped over:

- Flip over at the spot
- Respawn nearby without repairing the viehicle, with a penalty of not being able to move for a few seconds
- Repair at the spot, requires car to not be moving, and prevents moving for a few seconds.

Most events will have no recovery at all, or only flippig over enabled, some will have other recovery options enabled.

## Career

The career will have many events that earn money and unlock new events, vehicles in the shop, and upgrades. All events have a predefined set of opponents. At the beginning the player will only be able to compete with opponents in beginner events, but as they unlock, buy and upgrade better vehicles, they are able to win harder events. All vehicles have a performance rating for racing and one for derby. Most events allow any vehicle with no performance rating cap, or give player a specific vehicle. A few events will only allow vehicles under a specific performance rating. This is going to be the main game loop, and it will be rather long like in Gran Turismo 1-4.

## Free play

In free play you pick any unlocked car, map, select any gamemode, and you can pick opponents or let them be generated based on your car's performance ratings.

## Coding guide for AI agents

- You can edit everything except this file (AGENTS.md), this file is written by the user.
- Everything else in this project has been written by AI agents in previous sessions, and you have full control over all code, dependencies, tooling, style, instructions, etc.
- Instructions other than this file are not necessarily authoritative (may be outdated or written by older and less capable models). You can revise them if you see fit.
- Write in your normal style, don't try to explicitly mimic existing style, this can lead to style collapse.
- You will keep working on this project in future sessions, so ensure maintainability.
- You should be very proactive with maintaining this project, if you encounter a difficulty, make sure to improve the code or the tooling so that future sessions will not encounter it. This includes improving logging, tests, development documentation, and setting up development tools. It is also completely acceptable to add and change dependencies as well do big rewrites and breaking changes if necessary.
- You are also responsible for handling git, push your changes to github when you are done.

## Project specific guide

- Game engine - bevy (Rust).
- To simplify the development of large amount of content, everything should be moddable, and all base content in the game should also be implemented as mods. Make it easy to add new vehicles, maps and other types of content.
- All screenshot/keypress tests should be performed through special API in game, not by sending commands to window manager.
- This is a big project and we will be working on it in increments.