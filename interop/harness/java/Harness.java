// Verifies each callback of cases.tsv with the Java library.
// Usage: java -cp <classes> Harness <folder>
import io.github.straventa.latih.RejectedException;
import io.github.straventa.latih.Verifier;
import java.io.IOException;
import java.nio.charset.StandardCharsets;
import java.nio.file.Files;
import java.nio.file.Path;
import java.util.ArrayList;
import java.util.Base64;
import java.util.LinkedHashMap;
import java.util.List;
import java.util.Map;

public class Harness {
    public static void main(String[] args) throws IOException {
        Path dir = Path.of(args[0]);
        Verifier rsa = Verifier.rsa(Files.readString(dir.resolve("provider_public.pem")).strip(), null);
        Verifier hmac = Verifier.hmac(Files.readString(dir.resolve("client_secret")).strip(), null);
        for (String line : Files.readAllLines(dir.resolve("cases.tsv"))) {
            String[] field = line.split("\t");
            Map<String, List<String>> headers = new LinkedHashMap<>();
            String lines = new String(Base64.getDecoder().decode(field[3]), StandardCharsets.UTF_8);
            for (String header : lines.split("\n")) {
                String[] pair = header.split(": ", 2);
                headers.computeIfAbsent(pair[0], k -> new ArrayList<>()).add(pair[1]);
            }
            String result = "ok";
            try {
                Verifier verifier = field[1].equals("hmac") ? hmac : rsa;
                verifier.verify("POST", field[2], headers, Base64.getDecoder().decode(field[4]));
            } catch (RejectedException refused) {
                result = "refused";
            }
            System.out.println(field[0] + "\t" + result);
        }
    }
}
