-- What a plugin's test is given: `PluginTest` in types/moonframe.d.luau. The
-- host's functions answer a problem, then a value; the problem is raised
-- here, at the line of the test that called.
local host = ...

local function checked(call)
	return function(...)
		local problem, value = call(...)
		if problem then
			error(problem, 2)
		end
		return value
	end
end

local function same(a, b)
	if type(a) ~= "table" or type(b) ~= "table" then
		return a == b
	end
	for key, value in a do
		if not same(value, b[key]) then
			return false
		end
	end
	for key in b do
		if a[key] == nil then
			return false
		end
	end
	return true
end

local test = {}

test.json = checked(host.json)

function test.open(name)
	local problem, app = host.open(name)
	if problem then
		error(problem, 2)
	end
	for key, call in app do
		app[key] = checked(call)
	end
	return app
end

function test.equal(got, want)
	if not same(got, want) then
		error(`got {host.show(got)}, not {host.show(want)}`, 2)
	end
end

function test.has(text, part)
	if not string.find(text, part, 1, true) then
		error(`no "{part}" in "{text}"`, 2)
	end
end

function test.lacks(text, part)
	if string.find(text, part, 1, true) then
		error(`"{part}" is in "{text}"`, 2)
	end
end

return test
