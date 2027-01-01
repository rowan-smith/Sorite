// Next runs by org.quartz.CronExpression of Quartz 2.5.x (Java).
import java.io.*; import java.time.*; import java.util.*;
import org.quartz.CronExpression;

public class Q {
    public static void main(String[] a) throws Exception {
        BufferedReader in = new BufferedReader(new InputStreamReader(System.in));
        for (String line; (line = in.readLine()) != null; ) {
            StringBuilder out = new StringBuilder();
            try {
                CronExpression c = new CronExpression(line);
                c.setTimeZone(TimeZone.getTimeZone(a[0]));
                Date t = Date.from(Instant.parse(a[1]));
                for (int i = 0; i < 8; i++) {
                    t = c.getNextValidTimeAfter(t);
                    if (t == null) break;
                    out.append(' ').append(t.getTime() / 1000);
                }
                System.out.println(line + "\t" + (out.length() == 0 ? " " : out));
            } catch (Exception e) {
                System.out.println(line + "\tE");
                if (a.length > 2) System.err.println(line + ": " + e.getMessage());
            }
        }
    }
}
