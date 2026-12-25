package io.github.straventa.latih;

/** A key or secret that cannot be used. The message never holds any part of it. */
public final class BadKeyException extends IllegalArgumentException {
    private static final long serialVersionUID = 1L;

    public enum Problem {
        PRIVATE("not an RSA private key in PKCS#8 PEM (BEGIN PRIVATE KEY)"),
        PUBLIC("not an RSA public key in PEM (BEGIN PUBLIC KEY)"),
        TOO_SHORT("the RSA key is shorter than 2048 bits"),
        BLANK_SECRET("the client secret is blank"),
        SECRET_IS_PEM("the client secret is a PEM key, not a shared secret");

        private final String message;

        Problem(String message) {
            this.message = message;
        }
    }

    private final Problem problem;

    BadKeyException(Problem problem) {
        super(problem.message);
        this.problem = problem;
    }

    public Problem problem() {
        return problem;
    }
}
