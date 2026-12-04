package org.zar.jarlib.jni;

import static org.junit.jupiter.api.Assertions.assertEquals;
import static org.junit.jupiter.api.Assertions.assertFalse;
import static org.junit.jupiter.api.Assertions.assertThrows;
import static org.junit.jupiter.api.Assertions.assertTrue;

import java.io.IOException;
import java.nio.file.Files;
import java.nio.file.Path;
import java.nio.charset.StandardCharsets;
import java.util.List;
import java.util.Map;
import java.util.concurrent.Executors;
import java.util.concurrent.Future;
import org.junit.jupiter.api.Test;

final class ZarLibraryTest {
    private static Path testDirectory() throws IOException {
        return Files.createTempDirectory(Path.of("").toAbsolutePath(), "jni-test-");
    }

    private static String quote(String value) {
        return "\"" + value.replace("\\", "\\\\").replace("\"", "\\\"") + "\"";
    }

    @Test
    void removesSelectedCommitsWithPasswords() throws Exception {
        Path directory = testDirectory();
        try {
            Path first = directory.resolve("first");
            Path second = directory.resolve("second");
            Path archive = directory.resolve("archive.zar");
            Path output = directory.resolve("output.zar");
            Files.writeString(first, "first");
            Files.writeString(second, "second");
            ZarLibrary.createArchive("{\"archive\":" + quote(archive.toString())
                    + ",\"paths\":[" + quote(first.toString()) + "]}");
            ZarLibrary.addArchive("{\"archive\":" + quote(archive.toString())
                    + ",\"paths\":[" + quote(second.toString()) + "]}");
            ZarLibrary.encryptArchiveCommits("{\"archive\":" + quote(archive.toString())
                    + ",\"from_id\":\"00000002\",\"to_id\":\"00000002\","
                    + "\"new_password\":\"secret\",\"encryption_scope\":\"header-and-data\"}");
            assertThrows(ZarException.class, () -> ZarLibrary.removeArchiveCommits(
                    archive, List.of("00000001"), output, null, Map.of()));
            assertTrue(ZarLibrary.removeArchiveCommits(archive, List.of("00000001"), output, null,
                    Map.of("00000002", "secret".getBytes(StandardCharsets.UTF_8))));
            assertTrue(ZarLibrary.checkArchive("{\"archive\":" + quote(archive.toString())
                    + ",\"password\":\"secret\"}").contains("\"commits\":2"));
            assertTrue(ZarLibrary.checkArchive("{\"archive\":" + quote(output.toString())
                    + ",\"password\":\"secret\"}").contains("\"commits\":1"));
            assertThrows(ZarException.class, () -> ZarLibrary.removeArchiveCommits(
                    archive, List.of("00000001"), null, new byte[] {0, (byte) 255}, Map.of()));
        } finally {
            deleteTree(directory);
        }
    }

    @Test
    void exercisesAllOperationsAndEncryption() throws Exception {
        Path directory = testDirectory();
        try {
            Path input = Files.createDirectories(directory.resolve("input"));
            Files.writeString(input.resolve("alpha.txt"), "alpha contents");
            Files.write(input.resolve("beta.bin"), new byte[] {0, 1, 2, 3});
            Path archive = directory.resolve("sample.zar");
            String createRequest = "{\"archive\":" + quote(archive.toString())
                    + ",\"paths\":[" + quote(input.toString())
                    + "],\"block_size\":65536}";
            assertTrue(ZarLibrary.createArchive(createRequest).contains("\"block_size\":65536"));
            assertTrue(ZarLibrary.listArchive("{\"archive\":" + quote(archive.toString()) + "}")
                    .contains("alpha.txt"));
            assertTrue(ZarLibrary.grepArchive("{\"archive\":" + quote(archive.toString())
                    + ",\"file_filter\":\"*.txt\",\"pattern\":\"alpha\"}")
                    .contains("\"is_match\":true"));
            assertTrue(ZarLibrary.infoArchive("{\"archive\":" + quote(archive.toString()) + "}")
                    .contains("\"id\":\"00000001\""));
            assertTrue(ZarLibrary.checkArchive("{\"archive\":" + quote(archive.toString()) + "}")
                    .contains("\"commits\":1"));
            Path metadataArchive = directory.resolve("metadata.zar");
            ZarLibrary.createArchive("{\"archive\":" + quote(metadataArchive.toString())
                    + ",\"paths\":[" + quote(input.resolve("alpha.txt").toString()) + "]}");
            assertEquals("{}", ZarLibrary.readCustomMetadata(
                    "{\"archive\":" + quote(metadataArchive.toString()) + "}"));
            assertEquals("null", ZarLibrary.updateCustomMetadata(
                    "{\"archive\":" + quote(metadataArchive.toString())
                            + ",\"set\":{\"author\":\"Jane\",\"revision\":3,"
                            + "\"ratio\":1.5}}"));
            String metadata = ZarLibrary.readCustomMetadata(
                    "{\"archive\":" + quote(metadataArchive.toString()) + "}");
            assertTrue(metadata.contains("\"author\":\"Jane\""));
            assertTrue(metadata.contains("\"revision\":3"));
            assertTrue(metadata.contains("\"ratio\":1.5"));
            ZarLibrary.updateCustomMetadata(
                    "{\"archive\":" + quote(metadataArchive.toString())
                            + ",\"set\":{\"revision\":4},\"remove\":[\"author\"]}");
            metadata = ZarLibrary.readCustomMetadata(
                    "{\"archive\":" + quote(metadataArchive.toString()) + "}");
            assertFalse(metadata.contains("\"author\""));
            assertTrue(metadata.contains("\"revision\":4"));
            assertThrows(ZarException.class, () -> ZarLibrary.updateCustomMetadata(
                    "{\"archive\":" + quote(metadataArchive.toString())
                            + ",\"set\":{\"invalid\":true}}"));
            assertTrue(ZarLibrary.extractArchiveToMemory(
                    "{\"archive\":" + quote(archive.toString())
                            + ",\"offset\":1,\"size_limit\":2}")
                    .contains("[108,112]"));

            Path destination = directory.resolve("restored");
            assertTrue(ZarLibrary.extractArchive(
                    "{\"archive\":" + quote(archive.toString())
                            + ",\"destination\":" + quote(destination.toString())
                            + ",\"dry_run\":true}").contains("\"dry_run\":true"));
            assertFalse(Files.exists(destination));
            ZarLibrary.extractArchive(
                    "{\"archive\":" + quote(archive.toString())
                            + ",\"destination\":" + quote(destination.toString()) + "}");
            assertThrows(ZarException.class, () -> ZarLibrary.extractArchive(
                    "{\"archive\":" + quote(archive.toString())
                            + ",\"destination\":" + quote(destination.toString()) + "}"));
            ZarLibrary.extractArchive(
                    "{\"archive\":" + quote(archive.toString())
                            + ",\"destination\":" + quote(destination.toString())
                            + ",\"existing\":\"skip\"}");
            try (var extracted = Files.walk(destination)) {
                assertTrue(extracted.anyMatch(path -> path.getFileName().toString().equals("alpha.txt")));
            }
            ZarLibrary.extractArchive(
                    "{\"archive\":" + quote(archive.toString())
                            + ",\"destination\":" + quote(destination.toString())
                            + ",\"existing\":\"overwrite\"}");

            Path second = directory.resolve("second.txt");
            Files.writeString(second, "second");
            ZarLibrary.addArchive("{\"archive\":" + quote(archive.toString())
                    + ",\"paths\":[" + quote(second.toString()) + "]}");
            assertTrue(ZarLibrary.listArchive("{\"archive\":" + quote(archive.toString()) + "}")
                    .contains("second.txt"));
            ZarLibrary.joinArchive("{\"archive\":" + quote(archive.toString())
                    + ",\"from_id\":\"00000001\",\"to_id\":\"00000002\"}");
            ZarLibrary.removeArchive("{\"archive\":" + quote(archive.toString())
                    + ",\"paths\":[" + quote(directory.getFileName() + "/second.txt") + "]}");
            assertFalse(ZarLibrary.listArchive("{\"archive\":" + quote(archive.toString()) + "}")
                    .contains("second.txt"));
            assertTrue(ZarLibrary.checkArchive("{\"archive\":" + quote(archive.toString()) + "}")
                    .contains("\"commits\":2"));
            ZarLibrary.undoArchive("{\"archive\":" + quote(archive.toString())
                    + ",\"commits\":1}");
            assertTrue(ZarLibrary.checkArchive("{\"archive\":" + quote(archive.toString()) + "}")
                    .contains("\"commits\":1"));
            assertThrows(ZarException.class, () -> ZarLibrary.undoArchive(
                    "{\"archive\":" + quote(archive.toString()) + ",\"commits\":1}"));
            assertThrows(ZarException.class, () -> ZarLibrary.createArchive(
                    "{\"archive\":" + quote(directory.resolve("bad.zar").toString())
                            + ",\"paths\":[" + quote(second.toString())
                            + "],\"block_size\":1}"));
            Path filtered = directory.resolve("filtered.zar");
            ZarLibrary.createArchive("{\"archive\":" + quote(filtered.toString())
                    + ",\"paths\":[" + quote(input.toString())
                    + "],\"include_files\":[\"*.txt\"]}");
            String filteredListing = ZarLibrary.listArchive(
                    "{\"archive\":" + quote(filtered.toString()) + "}");
            assertTrue(filteredListing.contains("alpha.txt"));
            assertFalse(filteredListing.contains("beta.bin"));

            Path encrypted = directory.resolve("encrypted.zar");
            ZarLibrary.createArchive("{\"archive\":" + quote(encrypted.toString())
                    + ",\"paths\":[" + quote(input.resolve("alpha.txt").toString())
                    + "],\"password\":\"secret\",\"aead\":\"chacha20-poly1305\"}");
            assertTrue(ZarLibrary.checkArchive("{\"archive\":" + quote(encrypted.toString())
                    + ",\"password\":\"secret\"}").contains("\"commits\":1"));
            assertTrue(ZarLibrary.extractArchiveToMemory(
                    "{\"archive\":" + quote(encrypted.toString())
                            + ",\"password\":\"secret\"}")
                    .contains("[97,108,112,104,97,32,99,111,110,116,101,110,116,115]"));
            assertThrows(ZarException.class, () -> ZarLibrary.checkArchive(
                    "{\"archive\":" + quote(encrypted.toString())
                            + ",\"password\":\"wrong\"}"));
            Path perCommit = directory.resolve("per-commit.zar");
            ZarLibrary.createArchive("{\"archive\":" + quote(perCommit.toString())
                    + ",\"paths\":[" + quote(input.resolve("alpha.txt").toString())
                    + "],\"password\":\"first\",\"encryption_scope\":\"data\"}");
            ZarLibrary.addArchive("{\"archive\":" + quote(perCommit.toString())
                    + ",\"paths\":[" + quote(input.resolve("alpha.txt").toString())
                    + "],\"password\":\"second\","
                    + "\"passwords\":{\"00000001\":\"first\"},"
                    + "\"encryption_scope\":\"data\"}");
            String unlocked = ZarLibrary.extractArchiveToMemory(
                    "{\"archive\":" + quote(perCommit.toString())
                            + ",\"passwords\":{\"00000001\":\"first\","
                            + "\"00000002\":\"second\"}}");
            assertTrue(unlocked.contains("alpha.txt"));

            Path transform = directory.resolve("transform.zar");
            Path transformOutput = directory.resolve("transform-output.zar");
            ZarLibrary.createArchive("{\"archive\":" + quote(transform.toString())
                    + ",\"paths\":[" + quote(input.resolve("alpha.txt").toString()) + "]}");
            ZarLibrary.addArchive("{\"archive\":" + quote(transform.toString())
                    + ",\"paths\":[" + quote(second.toString()) + "]}");
            ZarLibrary.encryptArchiveCommits("{\"archive\":" + quote(transform.toString())
                    + ",\"from_id\":\"00000002\",\"to_id\":\"00000002\","
                    + "\"output\":" + quote(transformOutput.toString())
                    + ",\"new_password\":\"transform-password\","
                    + "\"encryption_scope\":\"header-and-data\",\"strict\":true}");
            assertTrue(ZarLibrary.infoArchive(
                    "{\"archive\":" + quote(transformOutput.toString()) + "}")
                    .contains("\"header_encrypted\":true"));
            ZarLibrary.decryptArchiveCommits("{\"archive\":" + quote(transformOutput.toString())
                    + ",\"from_id\":\"00000002\",\"to_id\":\"00000002\","
                    + "\"password\":\"transform-password\",\"strict\":true}");
            assertFalse(ZarLibrary.infoArchive(
                    "{\"archive\":" + quote(transformOutput.toString()) + "}")
                    .contains("\"header_encrypted\":true"));
        } finally {
            deleteTree(directory);
        }
    }

    @Test
    void validatesRequestsAndSupportsConcurrentCalls() throws Exception {
        assertThrows(ZarException.class, () -> ZarLibrary.executeJson("info_archive", "{"));
        assertThrows(ZarException.class, () -> ZarLibrary.executeJson("unknown", "{}"));
        assertThrows(ZarException.class, () -> ZarLibrary.executeJson("info_archive", "[]"));
        Path directory = testDirectory();
        var executor = Executors.newFixedThreadPool(4);
        try {
            Future<?>[] calls = new Future<?>[4];
            for (int index = 0; index < calls.length; index++) {
                final int current = index;
                calls[index] = executor.submit(() -> {
                    try {
                        Path input = directory.resolve("thread-" + current + ".txt");
                        Path archive = directory.resolve("thread-" + current + ".zar");
                        Files.writeString(input, "data-" + current);
                        ZarLibrary.createArchive("{\"archive\":" + quote(archive.toString())
                                + ",\"paths\":[" + quote(input.toString()) + "]}");
                        assertTrue(ZarLibrary.checkArchive(
                                "{\"archive\":" + quote(archive.toString()) + "}")
                                .contains("\"commits\":1"));
                    } catch (Exception exception) {
                        throw new RuntimeException(exception);
                    }
                });
            }
            for (Future<?> call : calls) {
                call.get();
            }
        } finally {
            executor.shutdownNow();
            deleteTree(directory);
        }
    }

    private static void deleteTree(Path directory) throws IOException {
        if (Files.exists(directory)) {
            try (var paths = Files.walk(directory)) {
                paths.sorted(java.util.Comparator.reverseOrder()).forEach(path -> {
                    try {
                        Files.deleteIfExists(path);
                    } catch (IOException exception) {
                        throw new RuntimeException(exception);
                    }
                });
            }
        }
    }
}
