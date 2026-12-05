-- Camera Shakify for RuStudio (Clean-Room Procedural 6-DOF Camera Shake Plugin)
-- True real-time multi-octave procedural camera shake (never prerecorded loops).
-- Compatible with RuStudio & Roblox Studio Plugin API.

local RunService = game:GetService("RunService")
local ReplicatedStorage = game:GetService("ReplicatedStorage")
local StarterPlayer = game:GetService("StarterPlayer")

local toolbar = plugin:CreateToolbar("Camera Shakify")
local toggleBtn = toolbar:CreateButton(
	"CameraShakifyToggle",
	"Open procedural 6-DOF Camera Shakify panel",
	"rbxassetid://6031280882",
	"Camera Shakify"
)

local widgetInfo = DockWidgetPluginGuiInfo.new(
	Enum.InitialDockState.Float,
	false,
	false,
	310,
	460,
	260,
	340
)
local widget = plugin:CreateDockWidgetPluginGui("RuStudio_CameraShakify", widgetInfo)
widget.Title = "Camera Shakify (Procedural)"

-- Deterministic hash + smooth 1D value noise + fBm for organic handheld motion
local function hash1(n)
	local x = math.sin(n * 127.1 + 311.7) * 43758.5453123
	return (x - math.floor(x)) * 2.0 - 1.0
end

local function smoothstep(t)
	return t * t * (3.0 - 2.0 * t)
end

local function noise1D(x)
	local i = math.floor(x)
	local f = smoothstep(x - i)
	return hash1(i) * (1.0 - f) + hash1(i + 1) * f
end

local function fbm(t, seed, octaves, roughness)
	local sum = 0.0
	local amp = 1.0
	local freq = 1.0
	local norm = 0.0
	for o = 1, math.clamp(math.floor(octaves + 0.5), 1, 5) do
		sum += noise1D(t * freq + seed * 37.3 + o * 19.7) * amp
		norm += amp
		amp *= roughness
		freq *= 2.07
	end
	if norm > 0 then return sum / norm else return 0.0 end
end

local PRESETS = {
	{ name = "Handheld Subtle",      intensity = 0.45, speed = 1.15, octaves = 3, roughness = 0.50, posScale = 0.08, rotScale = 0.85, fovKick = 0.0 },
	{ name = "Handheld Documentary", intensity = 0.85, speed = 1.65, octaves = 3, roughness = 0.55, posScale = 0.14, rotScale = 1.45, fovKick = 0.0 },
	{ name = "Handheld Action",      intensity = 1.35, speed = 2.80, octaves = 4, roughness = 0.62, posScale = 0.22, rotScale = 2.40, fovKick = 0.4 },
	{ name = "Breathing / Idle",     intensity = 0.35, speed = 0.42, octaves = 2, roughness = 0.40, posScale = 0.06, rotScale = 0.55, fovKick = 0.0 },
	{ name = "Sprint / Chase",       intensity = 1.25, speed = 4.20, octaves = 3, roughness = 0.58, posScale = 0.25, rotScale = 2.80, fovKick = 0.8 },
	{ name = "Vehicle / Engine",     intensity = 0.70, speed = 8.50, octaves = 4, roughness = 0.68, posScale = 0.07, rotScale = 0.90, fovKick = 0.0 },
	{ name = "Earthquake",           intensity = 2.20, speed = 6.20, octaves = 4, roughness = 0.72, posScale = 0.45, rotScale = 4.20, fovKick = 1.2 },
	{ name = "Explosion Impact",     intensity = 3.00, speed = 11.0, octaves = 4, roughness = 0.75, posScale = 0.65, rotScale = 6.50, fovKick = 3.5 },
}

local state = {
	presetIdx = 1,
	preview = false,
	intensity = PRESETS[1].intensity,
	speed = PRESETS[1].speed,
	octaves = PRESETS[1].octaves,
	roughness = PRESETS[1].roughness,
	posScale = PRESETS[1].posScale,
	rotScale = PRESETS[1].rotScale,
	fovKick = PRESETS[1].fovKick,
	seed = 1,
	bakeDuration = 3.0,
	bakeFps = 30,
}

local function evaluateShake(t)
	local st = t * state.speed
	local s = state.seed
	local oct = state.octaves
	local rough = state.roughness
	local inten = state.intensity

	local px = fbm(st, s + 1.1, oct, rough) * state.posScale * inten
	local py = fbm(st, s + 2.3, oct, rough) * state.posScale * inten
	local pz = fbm(st, s + 3.7, oct, rough) * state.posScale * 0.5 * inten

	local rx = math.rad(fbm(st, s + 5.1, oct, rough) * state.rotScale * inten)
	local ry = math.rad(fbm(st, s + 7.3, oct, rough) * state.rotScale * inten)
	local rz = math.rad(fbm(st, s + 11.9, oct, rough) * state.rotScale * 1.25 * inten)

	local fovDelta = fbm(st * 1.3, s + 17.1, 2, 0.5) * state.fovKick * inten
	return CFrame.new(px, py, pz) * CFrame.Angles(rx, ry, rz), fovDelta
end

-- Build compact dark UI inside DockWidget
local root = Instance.new("ScrollingFrame")
root.Size = UDim2.fromScale(1, 1)
root.CanvasSize = UDim2.new(0, 0, 0, 560)
root.ScrollBarThickness = 6
root.BackgroundColor3 = Color3.fromRGB(28, 30, 36)
root.BorderSizePixel = 0
root.Parent = widget

local pad = Instance.new("UIPadding")
pad.PaddingLeft = UDim.new(0, 10)
pad.PaddingRight = UDim.new(0, 10)
pad.PaddingTop = UDim.new(0, 8)
pad.PaddingBottom = UDim.new(0, 8)
pad.Parent = root

local list = Instance.new("UIListLayout")
list.Padding = UDim.new(0, 6)
list.SortOrder = Enum.SortOrder.LayoutOrder
list.Parent = root

local statusLbl = Instance.new("TextLabel")
statusLbl.Size = UDim2.new(1, 0, 0, 22)
statusLbl.BackgroundTransparency = 1
statusLbl.TextColor3 = Color3.fromRGB(160, 210, 255)
statusLbl.Font = Enum.Font.SourceSansSemibold
statusLbl.TextSize = 14
statusLbl.TextXAlignment = Enum.TextXAlignment.Left
statusLbl.Text = "Preset: Handheld Subtle"
statusLbl.LayoutOrder = 1
statusLbl.Parent = root

local function makeBtn(text, order, color, onClick)
	local b = Instance.new("TextButton")
	b.Size = UDim2.new(1, 0, 0, 30)
	b.BackgroundColor3 = color
	b.TextColor3 = Color3.fromRGB(245, 247, 250)
	b.Font = Enum.Font.SourceSansBold
	b.TextSize = 14
	b.Text = text
	b.LayoutOrder = order
	b.AutoButtonColor = true
	local c = Instance.new("UICorner")
	c.CornerRadius = UDim.new(0, 6)
	c.Parent = b
	b.MouseButton1Click:Connect(onClick)
	b.Parent = root
	return b
end

local previewBtn
local lastOffset = CFrame.identity
local lastFovDelta = 0.0
local elapsed = 0.0
local renderConn = nil

local function stopPreview()
	state.preview = false
	if renderConn then
		renderConn:Disconnect()
		renderConn = nil
	end
	local cam = workspace.CurrentCamera
	if cam then
		cam.CFrame = cam.CFrame * lastOffset:Inverse()
		cam.FieldOfView = math.clamp(cam.FieldOfView - lastFovDelta, 1, 120)
	end
	lastOffset = CFrame.identity
	lastFovDelta = 0.0
	if previewBtn then
		previewBtn.Text = "Start Live Procedural Preview"
		previewBtn.BackgroundColor3 = Color3.fromRGB(46, 125, 232)
	end
end

local function startPreview()
	stopPreview()
	state.preview = true
	elapsed = 0.0
	previewBtn.Text = "Stop Live Preview"
	previewBtn.BackgroundColor3 = Color3.fromRGB(210, 68, 68)
	renderConn = RunService.Heartbeat:Connect(function(dt)
		local cam = workspace.CurrentCamera
		if not cam then
			return
		end
		-- Remove previous frame's additive offset so user camera orbit still works smoothly
		cam.CFrame = cam.CFrame * lastOffset:Inverse()
		cam.FieldOfView = math.clamp(cam.FieldOfView - lastFovDelta, 1, 120)

		elapsed += dt
		local off, dfov = evaluateShake(elapsed)
		cam.CFrame = cam.CFrame * off
		cam.FieldOfView = math.clamp(cam.FieldOfView + dfov, 1, 120)
		lastOffset = off
		lastFovDelta = dfov
	end)
end

previewBtn = makeBtn("Start Live Procedural Preview", 2, Color3.fromRGB(46, 125, 232), function()
	if state.preview then
		stopPreview()
	else
		startPreview()
	end
end)

local valueLabels = {}

local function addStepper(label, key, step, minV, maxV, order)
	local row = Instance.new("Frame")
	row.Size = UDim2.new(1, 0, 0, 26)
	row.BackgroundColor3 = Color3.fromRGB(38, 41, 50)
	row.BorderSizePixel = 0
	row.LayoutOrder = order
	local rc = Instance.new("UICorner")
	rc.CornerRadius = UDim.new(0, 5)
	rc.Parent = row
	row.Parent = root

	local lbl = Instance.new("TextLabel")
	lbl.Size = UDim2.new(1, -68, 1, 0)
	lbl.Position = UDim2.new(0, 8, 0, 0)
	lbl.BackgroundTransparency = 1
	lbl.TextColor3 = Color3.fromRGB(230, 234, 240)
	lbl.Font = Enum.Font.SourceSans
	lbl.TextSize = 13
	lbl.TextXAlignment = Enum.TextXAlignment.Left
	lbl.Text = string.format("%s: %.2f", label, state[key])
	lbl.Parent = row
	valueLabels[key] = lbl

	local minus = Instance.new("TextButton")
	minus.Size = UDim2.new(0, 26, 0, 22)
	minus.Position = UDim2.new(1, -58, 0, 2)
	minus.BackgroundColor3 = Color3.fromRGB(58, 62, 74)
	minus.TextColor3 = Color3.new(1, 1, 1)
	minus.Text = "-"
	minus.Font = Enum.Font.SourceSansBold
	minus.TextSize = 15
	minus.Parent = row
	minus.MouseButton1Click:Connect(function()
		local v = math.clamp(state[key] - step, minV, maxV)
		state[key] = v
		lbl.Text = string.format("%s: %.2f", label, v)
	end)

	local plus = Instance.new("TextButton")
	plus.Size = UDim2.new(0, 26, 0, 22)
	plus.Position = UDim2.new(1, -28, 0, 2)
	plus.BackgroundColor3 = Color3.fromRGB(58, 62, 74)
	plus.TextColor3 = Color3.new(1, 1, 1)
	plus.Text = "+"
	plus.Font = Enum.Font.SourceSansBold
	plus.TextSize = 15
	plus.Parent = row
	plus.MouseButton1Click:Connect(function()
		local v = math.clamp(state[key] + step, minV, maxV)
		state[key] = v
		lbl.Text = string.format("%s: %.2f", label, v)
	end)
end

local function refreshLabels()
	local map = {
		intensity = "Intensity",
		speed = "Speed / Freq",
		octaves = "Octaves",
		roughness = "Roughness",
		posScale = "Position Scale",
		rotScale = "Rotation Scale",
		fovKick = "FOV Kick",
		seed = "Seed",
	}
	for k, name in pairs(map) do
		if valueLabels[k] then
			valueLabels[k].Text = string.format("%s: %.2f", name, (state :: any)[k])
		end
	end
end

makeBtn("Cycle Preset (8 Realistic Profiles)", 3, Color3.fromRGB(64, 70, 86), function()
	state.presetIdx = (state.presetIdx % #PRESETS) + 1
	local p = PRESETS[state.presetIdx]
	state.intensity = p.intensity
	state.speed = p.speed
	state.octaves = p.octaves
	state.roughness = p.roughness
	state.posScale = p.posScale
	state.rotScale = p.rotScale
	state.fovKick = p.fovKick
	statusLbl.Text = "Preset: " .. p.name
	refreshLabels()
end)

addStepper("Intensity", "intensity", 0.15, 0.0, 10.0, 4)
addStepper("Speed / Freq", "speed", 0.25, 0.1, 30.0, 5)
addStepper("Octaves", "octaves", 1.0, 1.0, 5.0, 6)
addStepper("Roughness", "roughness", 0.05, 0.1, 0.95, 7)
addStepper("Position Scale", "posScale", 0.04, 0.0, 3.0, 8)
addStepper("Rotation Scale", "rotScale", 0.25, 0.0, 20.0, 9)
addStepper("FOV Kick", "fovKick", 0.25, 0.0, 15.0, 10)
addStepper("Seed", "seed", 1.0, 1.0, 999.0, 11)

-- Bake procedural camera shake keyframes into ReplicatedStorage.CameraShakifyTrack (readable by RuANIMATOR & scripts)
makeBtn("Bake 3s Keyframes to CameraTrack", 12, Color3.fromRGB(48, 148, 92), function()
	local wasPreview = state.preview
	if wasPreview then stopPreview() end
	local cam = workspace.CurrentCamera
	if not cam then
		statusLbl.Text = "No CurrentCamera found"
		return
	end
	local baseCf = cam.CFrame
	local baseFov = cam.FieldOfView
	local folder = ReplicatedStorage:FindFirstChild("CameraShakifyTrack")
	if folder then folder:Destroy() end
	local f = Instance.new("Folder")
	f.Name = "CameraShakifyTrack"
	f.Parent = ReplicatedStorage
	local frames = math.floor(state.bakeDuration * state.bakeFps)
	for i = 0, frames do
		local t = i / state.bakeFps
		local off, dfov = evaluateShake(t)
		local cfVal = Instance.new("CFrameValue")
		cfVal.Name = string.format("Frame_%04d", i)
		cfVal.Value = baseCf * off
		cfVal:SetAttribute("Time", t)
		cfVal:SetAttribute("FieldOfView", math.clamp(baseFov + dfov, 1, 120))
		cfVal.Parent = f
	end
	statusLbl.Text = string.format("Baked %d frames -> ReplicatedStorage.CameraShakifyTrack", frames + 1)
end)

-- Drop a clean runtime LocalScript into StarterPlayerScripts
makeBtn("Install Runtime LocalScript in Game", 13, Color3.fromRGB(116, 78, 210), function()
	local sps = StarterPlayer:FindFirstChild("StarterPlayerScripts")
	if not sps then
		sps = Instance.new("StarterPlayerScripts")
		sps.Parent = StarterPlayer
	end
	local existing = sps:FindFirstChild("CameraShakifyRuntime")
	if existing then existing:Destroy() end
	local ls = Instance.new("LocalScript")
	ls.Name = "CameraShakifyRuntime"
	ls.Source = string.format([[-- Auto-generated by Camera Shakify (Procedural 6-DOF)
local RunService = game:GetService("RunService")
local INTENSITY, SPEED, OCTAVES, ROUGH = %.3f, %.3f, %d, %.3f
local POS_SCALE, ROT_SCALE, FOV_KICK, SEED = %.3f, %.3f, %.3f, %d
local function hash1(n) local x = math.sin(n * 127.1 + 311.7) * 43758.5453123; return (x - math.floor(x)) * 2 - 1 end
local function noise1D(x) local i = math.floor(x); local f = x - i; f = f*f*(3-2*f); return hash1(i)*(1-f)+hash1(i+1)*f end
local function fbm(t, s)
	local sum, amp, freq, norm = 0, 1, 1, 0
	for o = 1, OCTAVES do sum += noise1D(t*freq + s*37.3 + o*19.7)*amp; norm += amp; amp *= ROUGH; freq *= 2.07 end
	return sum / math.max(norm, 1e-4)
end
local t = 0
RunService:BindToRenderStep("CameraShakifyRuntime", Enum.RenderPriority.Camera.Value + 1, function(dt)
	local cam = workspace.CurrentCamera
	if not cam then return end
	t += dt * SPEED
	local off = CFrame.new(fbm(t, SEED+1.1)*POS_SCALE*INTENSITY, fbm(t, SEED+2.3)*POS_SCALE*INTENSITY, fbm(t, SEED+3.7)*POS_SCALE*0.5*INTENSITY)
		* CFrame.Angles(math.rad(fbm(t, SEED+5.1)*ROT_SCALE*INTENSITY), math.rad(fbm(t, SEED+7.3)*ROT_SCALE*INTENSITY), math.rad(fbm(t, SEED+11.9)*ROT_SCALE*1.25*INTENSITY))
	cam.CFrame = cam.CFrame * off
end)
]], state.intensity, state.speed, math.floor(state.octaves), state.roughness, state.posScale, state.rotScale, state.fovKick, math.floor(state.seed))
	ls.Parent = sps
	statusLbl.Text = "Installed CameraShakifyRuntime in StarterPlayerScripts!"
end)

toggleBtn.Click:Connect(function()
	widget.Enabled = not widget.Enabled
	toggleBtn:SetActive(widget.Enabled)
	if not widget.Enabled and state.preview then
		stopPreview()
	end
end)

plugin.Unloading:Connect(function()
	stopPreview()
end)
