using System.Text;
using System.Text.Json;
using Xunit;
using Zar;

namespace Zar.Tests;

// All tests live in one class: they change the process working directory, so they must run serially.
public sealed partial class ZarLibTests : IDisposable
{
    private readonly string _oldDirectory = Directory.GetCurrentDirectory();
    private readonly string _temp = Directory.CreateTempSubdirectory("zar-cs-").FullName;

    public ZarLibTests() => Directory.SetCurrentDirectory(_temp);

    public void Dispose()
    {
        Directory.SetCurrentDirectory(_oldDirectory);
        Directory.Delete(_temp, true);
    }

    private static void Write(string name, byte[] contents)
    {
        var dir = Path.GetDirectoryName(name);
        if (!string.IsNullOrEmpty(dir))
        {
            Directory.CreateDirectory(dir);
        }
        File.WriteAllBytes(name, contents);
    }

    private static void Write(string name, string contents) => Write(name, Encoding.UTF8.GetBytes(contents));

    private static void Fixture()
    {
        Write("input/alpha.txt", "alpha contents");
        Write("input/nested/beta.bin", Enumerable.Range(0, 128).Select(i => (byte)i).ToArray());
        Write("input/empty.txt", Array.Empty<byte>());
    }

    private static void ExpectError(Func<string> action, string fragment)
    {
        var ex = Assert.Throws<ZarException>(action);
        Assert.Contains(fragment, ex.Message);
    }

    private static void AssertFile(Dictionary<string, byte[]> files, string path, string expected)
    {
        Assert.True(files.ContainsKey(path), $"memory extraction omitted {path}");
        Assert.Equal(expected, Encoding.UTF8.GetString(files[path]));
    }

    private static string[] PlannedFiles(string plan)
    {
        using var document = JsonDocument.Parse(plan);
        return document.RootElement
            .GetProperty("files")
            .EnumerateArray()
            .Select(file => file.GetProperty("path").GetString()!)
            .ToArray();
    }

    [Fact]
    public void DiffArchiveReturnsSizeMaps()
    {
        Write("input.txt", "old");
        var request = new { archive = "history.zar", paths = new[] { "input.txt" } };
        ZarLibrary.CreateArchive(request);
        Write("input.txt", "newer");
        ZarLibrary.AddArchive(request);
        using var result = JsonDocument.Parse(ZarLibrary.DiffArchive(new
        {
            archive = "history.zar", start = "00000001", end = "00000002"
        }));
        var entry = result.RootElement.GetProperty("changed").GetProperty("input.txt");
        Assert.Equal(3, entry.GetProperty("old_size").GetInt32());
        Assert.Equal(5, entry.GetProperty("new_size").GetInt32());
    }

    [Fact]
    public void RemoveArchiveCommitsPreservesSourceWhenOutputIsSpecified()
    {
        Write("first.txt", "first");
        Write("second.txt", "second");
        ZarLibrary.CreateArchive(new { archive = "history.zar", paths = new[] { "first.txt" } });
        ZarLibrary.AddArchive(new { archive = "history.zar", paths = new[] { "second.txt" } });
        Assert.True(ZarLibrary.RemoveArchiveCommits("history.zar", new[] { "00000002" }, "result.zar"));
        Assert.Contains("\"commits\":2", ZarLibrary.CheckArchive(new { archive = "history.zar" }));
        Assert.Contains("\"commits\":1", ZarLibrary.CheckArchive(new { archive = "result.zar" }));
        Assert.Throws<ZarException>(() => ZarLibrary.RemoveArchiveCommits("history.zar", new[] { "bad" }));
    }

    [Fact]
    public void FullArchiveOperations()
    {
        Fixture();
        var created = ZarLibrary.CreateArchive(new { archive = "sample.zar", paths = new[] { "input" }, block_size = 65536 });
        Assert.Contains("\"block_size\":65536", created);

        var listing = ZarLibrary.ListArchive(new { archive = "sample.zar" });
        Assert.Contains("\"path\":\"input/alpha.txt\"", listing);
        Assert.Contains("\"path\":\"input/nested\"", listing);
        Assert.Contains("\"path\":\"input/empty.txt\"", listing);
        Assert.Contains("\"size\":14", listing);
        var matches = ZarLibrary.GrepArchive(new { archive = "sample.zar", file_filter = "*.txt", pattern = "alpha" });
        Assert.Contains("\"path\":\"input/alpha.txt\"", matches);
        Assert.Contains("\"is_match\":true", matches);

        var report = ZarLibrary.CheckArchive(new { archive = "sample.zar" });
        Assert.Contains("\"commits\":1", report);
        Assert.Contains("\"logical_state_readable\":true", report);
        Assert.Contains("\"encrypted_blocks\":0", report);
        Assert.Contains("\"id\":\"00000001\"", ZarLibrary.InfoArchive(new { archive = "sample.zar" }));

        var plan = ZarLibrary.ExtractArchive(new { archive = "sample.zar", destination = "dry", dry_run = true });
        Assert.Contains("\"dry_run\":true", plan);
        Assert.Contains(Path.GetFullPath(Path.Combine("dry", "input", "alpha.txt")), PlannedFiles(plan));
        Assert.False(Directory.Exists("dry"));
        ZarLibrary.ExtractArchive(new { archive = "sample.zar", destination = "restored" });
        Assert.Equal("alpha contents", File.ReadAllText("restored/input/alpha.txt"));

        Write("keep.txt", "keep");
        Write("drop.bin", "drop");
        ExpectError(() => ZarLibrary.CreateArchive(new { archive = "bad-size.zar", paths = new[] { "keep.txt" }, block_size = 1 }), "block_size");
        ExpectError(() => ZarLibrary.CreateArchive(new { archive = "bad-level.zar", paths = new[] { "keep.txt" }, compression_level = 23 }), "compression_level");
        ZarLibrary.CreateArchive(new { archive = "filtered.zar", paths = new[] { "keep.txt", "drop.bin" }, block_size = 65536, include_files = new[] { "*.txt" } });
        listing = ZarLibrary.ListArchive(new { archive = "filtered.zar" });
        Assert.Contains("\"path\":\"keep.txt\"", listing);
        Assert.DoesNotContain("\"path\":\"drop.bin\"", listing);
        ExpectError(() => ZarLibrary.CreateArchive(new { archive = "filtered.zar", paths = new[] { "keep.txt" }, block_size = 65536 }), "already exists");
        ZarLibrary.CreateArchive(new { archive = "filtered.zar", paths = new[] { "keep.txt", "drop.bin" }, block_size = 65536, overwrite = true });

        Write("input/alpha.txt", "replaced");
        Write("input/nested/new.txt", "new");
        ZarLibrary.AddArchive(new { archive = "sample.zar", paths = new[] { "input/alpha.txt", "input/nested/new.txt" } });
        var memory = ZarLibrary.ExtractArchiveToMemory(new { archive = "sample.zar" });
        AssertFile(memory, "input/alpha.txt", "replaced");
        AssertFile(memory, "input/nested/new.txt", "new");
        Assert.DoesNotContain("input/nested/new.txt", ZarLibrary.ListArchive(new { archive = "sample.zar", to = "00000001" }));
        ExpectError(() => ZarLibrary.ListArchive(new { archive = "sample.zar", to = "ffffffff" }), "not found");

        var before = File.ReadAllBytes("sample.zar");
        ExpectError(() => ZarLibrary.RemoveArchive(new { archive = "sample.zar", paths = new[] { "missing" } }), "not found");
        Assert.Equal(before, File.ReadAllBytes("sample.zar"));
        ZarLibrary.RemoveArchive(new { archive = "sample.zar", paths = new[] { "input/nested" } });
        listing = ZarLibrary.ListArchive(new { archive = "sample.zar" });
        Assert.DoesNotContain("input/nested", listing);
        Assert.Contains("input/alpha.txt", listing);
        Assert.Contains("\"commits\":3", ZarLibrary.CheckArchive(new { archive = "sample.zar" }));

        Write("input/one.txt", "one");
        ZarLibrary.AddArchive(new { archive = "sample.zar", paths = new[] { "input/one.txt" } });
        Write("input/two.txt", "two");
        ZarLibrary.AddArchive(new { archive = "sample.zar", paths = new[] { "input/two.txt" } });
        Assert.Contains("\"id\":\"00000005\"", ZarLibrary.InfoArchive(new { archive = "sample.zar" }));
        ZarLibrary.JoinArchive(new { archive = "sample.zar", from_id = "00000003", to_id = "00000004" });
        listing = ZarLibrary.ListArchive(new { archive = "sample.zar" });
        Assert.Contains("input/one.txt", listing);
        Assert.Contains("input/two.txt", listing);
        Assert.Contains("\"id\":\"00000005\"", ZarLibrary.InfoArchive(new { archive = "sample.zar" }));

        Write("existing/input/alpha.txt", "keep existing");
        ExpectError(() => ZarLibrary.ExtractArchive(new { archive = "sample.zar", destination = "existing" }), "already exists");
        ZarLibrary.ExtractArchive(new { archive = "sample.zar", destination = "existing", existing = "skip" });
        Assert.Equal("keep existing", File.ReadAllText("existing/input/alpha.txt"));
        ZarLibrary.ExtractArchive(new { archive = "sample.zar", destination = "existing", existing = "overwrite" });
        Assert.Equal("replaced", File.ReadAllText("existing/input/alpha.txt"));

        plan = ZarLibrary.ExtractArchive(new { archive = "sample.zar", destination = "filtered-dry", dry_run = true, include_files = new[] { "*.txt" } });
        Assert.Contains(Path.GetFullPath(Path.Combine("filtered-dry", "input", "alpha.txt")), PlannedFiles(plan));
        Assert.DoesNotContain("beta.bin", plan);
        memory = ZarLibrary.ExtractArchiveToMemory(new
        {
            archive = "sample.zar", offset = 1, size_limit = 3,
            include_files = new[] { "*.txt" }, exclude_files = new[] { "input/empty.txt" },
        });
        AssertFile(memory, "input/alpha.txt", "epl");
        memory = ZarLibrary.ExtractArchiveToMemory(new { archive = "sample.zar", offset = 1000 });
        AssertFile(memory, "input/alpha.txt", "");
        AssertFile(memory, "input/empty.txt", "");

        Write("undo-first.txt", "first");
        Write("undo-second.txt", "second");
        ZarLibrary.CreateArchive(new { archive = "undo.zar", paths = new[] { "undo-first.txt" } });
        ZarLibrary.AddArchive(new { archive = "undo.zar", paths = new[] { "undo-second.txt" } });
        ZarLibrary.UndoArchive(new { archive = "undo.zar", commits = 1 });
        Assert.Contains("\"commits\":1", ZarLibrary.CheckArchive(new { archive = "undo.zar" }));
        ExpectError(
            () => ZarLibrary.UndoArchive(new { archive = "undo.zar", commits = 1 }),
            "first commit must be retained");
    }

    [Fact]
    public void CustomMetadataSupportsReadSetAndRemove()
    {
        Write("metadata-input.txt", "metadata test");
        ZarLibrary.CreateArchive(new
        {
            archive = "metadata.zar",
            paths = new[] { "metadata-input.txt" },
        });

        Assert.Empty(ZarLibrary.ReadCustomMetadata(new { archive = "metadata.zar" }));
        ZarLibrary.UpdateCustomMetadata(new
        {
            archive = "metadata.zar",
            set = new Dictionary<string, object>
            {
                ["author"] = "Jane",
                ["revision"] = 3,
                ["ratio"] = 1.5,
            },
        });
        var metadata = ZarLibrary.ReadCustomMetadata(new { archive = "metadata.zar" });
        Assert.Equal("Jane", metadata["author"].GetString());
        Assert.Equal(3, metadata["revision"].GetInt32());
        Assert.Equal(1.5, metadata["ratio"].GetDouble());

        ZarLibrary.UpdateCustomMetadata(new
        {
            archive = "metadata.zar",
            set = new Dictionary<string, object> { ["revision"] = 4 },
            remove = new[] { "author" },
        });
        metadata = ZarLibrary.ReadCustomMetadata(new { archive = "metadata.zar" });
        Assert.False(metadata.ContainsKey("author"));
        Assert.Equal(4, metadata["revision"].GetInt32());
        using var report = JsonDocument.Parse(
            ZarLibrary.CheckArchive(new { archive = "metadata.zar" }));
        Assert.Equal(3, report.RootElement.GetProperty("commits").GetInt32());
        ExpectError(
            () => ZarLibrary.UpdateCustomMetadata(new
            {
                archive = "metadata.zar",
                set = new Dictionary<string, object> { ["invalid"] = true },
            }),
            "metadata values must");
    }

    [Fact]
    public void EncryptionAndPerCommitPasswords()
    {
        Fixture();
        Write("keep.txt", "keep");
        var created = ZarLibrary.CreateArchive(new { archive = "encrypted.zar", paths = new[] { "input/alpha.txt" }, block_size = 65536, password = "secret" });
        Assert.Contains("\"aead\":\"aes-256-gcm\"", created);
        Assert.Contains("\"commits\":1", ZarLibrary.CheckArchive(new { archive = "encrypted.zar", password = "secret" }));
        Assert.Contains("input/alpha.txt", ZarLibrary.ListArchive(new { archive = "encrypted.zar", password = "secret" }));
        AssertFile(ZarLibrary.ExtractArchiveToMemory(new { archive = "encrypted.zar", password = "secret" }), "input/alpha.txt", "alpha contents");
        ExpectError(() => ZarLibrary.CheckArchive(new { archive = "encrypted.zar", password = "wrong" }), "authentication");
        Assert.Empty(PlannedFiles(ZarLibrary.ExtractArchive(new { archive = "encrypted.zar", destination = "locked" })));
        Assert.Empty(ZarLibrary.ExtractArchiveToMemory(new { archive = "encrypted.zar" }));
        Assert.Equal("[]", ZarLibrary.ListArchive(new { archive = "encrypted.zar" }));
        Assert.False(File.Exists("locked/input/alpha.txt"));

        var before = File.ReadAllBytes("encrypted.zar");
        ExpectError(() => ZarLibrary.AddArchive(new { archive = "encrypted.zar", paths = new[] { "keep.txt" } }), "encrypted");
        Assert.Equal(before, File.ReadAllBytes("encrypted.zar"));
        ZarLibrary.AddArchive(new
        {
            archive = "encrypted.zar", paths = new[] { "keep.txt" },
            passwords = new Dictionary<string, string> { ["00000001"] = "secret" },
        });
        var partial = ZarLibrary.ExtractArchiveToMemory(new { archive = "encrypted.zar" });
        Assert.Single(partial);
        AssertFile(partial, "keep.txt", "keep");
        var partialPlan = ZarLibrary.ExtractArchive(new { archive = "encrypted.zar", destination = "partial" });
        Assert.Equal(new[] { Path.GetFullPath("partial/keep.txt") }, PlannedFiles(partialPlan));
        Assert.Equal("keep", File.ReadAllText("partial/keep.txt"));
        Assert.False(File.Exists("partial/input/alpha.txt"));
        var complete = ZarLibrary.ExtractArchiveToMemory(new { archive = "encrypted.zar", password = "secret" });
        Assert.Equal(2, complete.Count);
        AssertFile(complete, "input/alpha.txt", "alpha contents");
        AssertFile(complete, "keep.txt", "keep");

        created = ZarLibrary.CreateArchive(new { archive = "chacha.zar", paths = new[] { "input/alpha.txt" }, block_size = 65536, password = "secret", aead = "chacha20-poly1305" });
        Assert.Contains("\"aead\":\"chacha20-poly1305\"", created);
        ZarLibrary.CheckArchive(new { archive = "chacha.zar", password = "secret" });
        ZarLibrary.ExtractArchive(new { archive = "chacha.zar", destination = "chacha-restored", password = "secret" });
        ZarLibrary.AddArchive(new
        {
            archive = "chacha.zar", paths = new[] { "input/alpha.txt" }, block_size = 65536,
            password = "second-secret", passwords = new Dictionary<string, string> { ["00000001"] = "secret" },
            aead = "aes-256-gcm", encryption_scope = "data",
        });
        ExpectError(() => ZarLibrary.ExtractArchive(new { archive = "chacha.zar", destination = "data-locked" }), "password");
        Assert.False(File.Exists("data-locked/input/alpha.txt"));
        var memory = ZarLibrary.ExtractArchiveToMemory(new
        {
            archive = "chacha.zar",
            passwords = new Dictionary<string, string> { ["00000001"] = "secret", ["00000002"] = "second-secret" },
        });
        AssertFile(memory, "input/alpha.txt", "alpha contents");
        Assert.Contains("\"data_encrypted\":true", ZarLibrary.InfoArchive(new { archive = "chacha.zar" }));

        ZarLibrary.EncryptArchiveCommits(new
        {
            archive = "chacha.zar",
            from_id = "00000001",
            to_id = "00000001",
            output = "transformed.zar",
            new_password = "transformed-secret",
            passwords = new Dictionary<string, string>
            {
                ["00000001"] = "secret",
                ["00000002"] = "second-secret",
            },
            aead = "chacha20-poly1305",
            encryption_scope = "header-and-data",
            strict = true,
        });
        var transformedPasswords = new Dictionary<string, string>
        {
            ["00000001"] = "transformed-secret",
            ["00000002"] = "second-secret",
        };
        Assert.Contains("\"commits\":2", ZarLibrary.CheckArchive(new
        {
            archive = "transformed.zar",
            passwords = transformedPasswords,
        }));
        ZarLibrary.DecryptArchiveCommits(new
        {
            archive = "transformed.zar",
            from_id = "00000001",
            to_id = "00000001",
            passwords = transformedPasswords,
            strict = true,
        });
        Assert.Contains("\"commits\":2", ZarLibrary.CheckArchive(new
        {
            archive = "transformed.zar",
            password = "second-secret",
        }));
    }

    [Fact]
    public void ConcurrentCalls()
    {
        Parallel.For(0, 4, new ParallelOptions { MaxDegreeOfParallelism = 4 }, index =>
        {
            var source = $"thread-{index}.bin";
            var archive = $"thread-{index}.zar";
            var contents = $"payload-{index}";
            Write(source, contents);
            ZarLibrary.CreateArchive(new { archive, paths = new[] { source }, block_size = 65536 });
            Assert.Contains("\"commits\":1", ZarLibrary.CheckArchive(new { archive }));
            AssertFile(ZarLibrary.ExtractArchiveToMemory(new { archive }), source, contents);
        });
    }

    [Theory]
    [InlineData("", "{}", "operation must not be empty")]
    [InlineData("info_archive", "{", "invalid request JSON")]
    [InlineData("info_archive", "[]", "must be an object")]
    [InlineData("unknown", "{}", "unknown operation")]
    [InlineData("info_archive\0", "{}", "NUL")]
    public void ExecuteJsonValidation(string operation, string request, string fragment)
    {
        ExpectError(() => ZarLibrary.ExecuteJson(operation, request), fragment);
    }
}
